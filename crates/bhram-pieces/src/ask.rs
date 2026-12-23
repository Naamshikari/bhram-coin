//! Which cell a member must show.

use bhram_core::hash::tagged_hash;
use bhram_core::Hash32;

/// One question: a cell anywhere in the history asked about, and which of
/// the columns the member keeps for the epoch that cell lies in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ask {
    /// Counted over all epochs, in cells of one column.
    pub cell: u64,
    pick: u64,
}
impl Ask {
    /// `lane` keeps the questions about different histories apart. The
    /// draw goes by bytes, not by blocks: leaving out the few largest
    /// blocks saves no more than it costs. `None` if there is no history.
    pub fn draw(seed: &Hash32, member: &Hash32, lane: &str, from: u64, to: u64) -> Option<Self> {
        let h = tagged_hash("piece-ask", &[&seed.0, &member.0, lane.as_bytes()]);
        let ([a, b, ..], _) = h.as_chunks::<8>() else {
            return None;
        };
        let cells = to.checked_sub(from)?;
        Some(Self {
            cell: from.checked_add(u64::from_le_bytes(*a).checked_rem(cells)?)?,
            pick: u64::from_le_bytes(*b),
        })
    }
    /// One of `columns`, those the member keeps for that epoch.
    pub fn column(&self, columns: &[u8]) -> Option<u8> {
        let at = self.pick.checked_rem(columns.len() as u64)?;
        columns.get(at as usize).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cell_is_asked_for_equally_often() {
        let seed = Hash32([9; 32]);
        let mut seen = [0u32; 10];
        for n in 0..10_000u64 {
            let m = Hash32(tagged_hash("test", &[&n.to_le_bytes()]));
            let a = Ask::draw(&seed, &m, "x", 5, 15).unwrap();
            seen[(a.cell - 5) as usize] += 1;
            assert!([3, 4, 9].contains(&a.column(&[3, 4, 9]).unwrap()));
            assert_ne!(Ask::draw(&seed, &m, "y", 0, u64::MAX), Ask::draw(&seed, &m, "x", 0, u64::MAX));
        }
        // 1,000 expected, standard deviation 30.
        assert!(seen.iter().all(|n| (850..1150).contains(n)), "{seen:?}");
        assert!(Ask::draw(&seed, &seed, "x", 5, 5).is_none());
        assert!(Ask::draw(&seed, &seed, "x", 6, 5).is_none());
        assert!(Ask::draw(&seed, &seed, "x", 0, 1).unwrap().column(&[]).is_none());
    }
}
