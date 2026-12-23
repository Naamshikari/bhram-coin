//! Makes chosen columns of one epoch and lane, from strips as they come,
//! in memory for a few parts only. All 96 columns are hashed on the way,
//! so the result is checked against the seal before it counts.

use crate::shelf::{columns_in, Head, Place, Result, Shelf};
use bhram_core::Hash32;
use bhram_ledger::duty::Lane;
use bhram_pieces::{part_top, Seal, Sealer, PART_BYTES};

pub(crate) struct Press<'a> {
    shelf: &'a Shelf,
    lane: Lane,
    epoch: u64,
    wanted: u128,
    sealer: Sealer,
    columns: Vec<Growing>,
}
struct Growing {
    place: Place,
    open: Vec<u8>,
    tops: Vec<Hash32>,
}

impl<'a> Press<'a> {
    pub fn new(shelf: &'a Shelf, lane: Lane, epoch: u64, wanted: u128) -> Self {
        let columns = columns_in(wanted)
            .map(|column| Growing {
                place: Place {
                    lane,
                    epoch,
                    column,
                },
                open: Vec::new(),
                tops: Vec::new(),
            })
            .collect();
        Self {
            shelf,
            lane,
            epoch,
            wanted,
            sealer: Sealer::default(),
            columns,
        }
    }
    /// The next strips of all 96 columns. `false`: they do not fit.
    pub fn push(&mut self, strips: &[Vec<u8>]) -> Result<bool> {
        if self.sealer.push(strips).is_err() {
            return Ok(false);
        }
        let mut whole = Vec::new();
        for c in &mut self.columns {
            if let Some(s) = strips.get(usize::from(c.place.column)) {
                c.open.extend_from_slice(s);
            }
            while c.open.len() >= PART_BYTES {
                let rest = c.open.split_off(PART_BYTES);
                whole.push(c.take(rest));
            }
        }
        if !whole.is_empty() {
            self.shelf.write(&whole)?;
        }
        Ok(true)
    }
    /// Keep the columns if everything together is what was sealed.
    pub fn finish(mut self, seal: &Seal) -> Result<bool> {
        if self.sealer.seal() != *seal {
            self.shelf.remove(self.lane, self.epoch, self.wanted)?;
            return Ok(false);
        }
        let mut rest = Vec::new();
        for c in self.columns.iter_mut().filter(|c| !c.open.is_empty()) {
            rest.push(c.take(Vec::new()));
        }
        self.shelf.write(&rest)?;
        let roots = self.sealer.roots();
        let done: Vec<(Place, Head)> = self
            .columns
            .into_iter()
            .filter_map(|c| {
                let beside = Seal::beside(&roots, c.place.column).ok()?;
                let tops = c.tops;
                Some((c.place, Head { tops, beside }))
            })
            .collect();
        self.shelf.finish(&done)?;
        Ok(true)
    }
}
impl Growing {
    fn take(&mut self, rest: Vec<u8>) -> (Place, u32, Vec<u8>) {
        let part = std::mem::replace(&mut self.open, rest);
        let n = u32::try_from(self.tops.len()).unwrap_or(u32::MAX);
        self.tops.push(part_top(&part));
        (self.place, n, part)
    }
}
