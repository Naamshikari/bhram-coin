//! Getting history back, and making one lost column again.

use crate::code::{combine, weights, COLUMNS, DATA};
use crate::error::{Error, Result};
use crate::seal::Seal;

/// The first 32 different columns of the right length.
fn enough<'a>(seal: &Seal, held: &[(u8, &'a [u8])]) -> Result<(Vec<u8>, Vec<&'a [u8]>)> {
    let mut names: Vec<u8> = Vec::with_capacity(DATA);
    let mut columns = Vec::with_capacity(DATA);
    for (at, c) in held {
        let known = usize::from(*at) < COLUMNS && c.len() as u64 == seal.len;
        if known && names.len() < DATA && !names.contains(at) {
            names.push(*at);
            columns.push(*c);
        }
    }
    if names.len() == DATA {
        Ok((names, columns))
    } else {
        Err(Error::TooFew { have: names.len() })
    }
}

/// Column `wanted` from any 32 others. Each of them must have passed
/// [`Seal::check_column`]; so must the result before it is kept, which
/// also shows that the hashes beside it, asked from a neighbour, are right.
pub fn repair(seal: &Seal, held: &[(u8, &[u8])], wanted: u8) -> Result<Vec<u8>> {
    if usize::from(wanted) >= COLUMNS {
        return Err(Error::NoSuchColumn);
    }
    let (names, columns) = enough(seal, held)?;
    weights(&names, wanted)
        .and_then(|w| combine(&w, &columns))
        .ok_or(Error::NoSuchColumn)
}

/// Everything about one sealed run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    /// What was cut, in order.
    pub items: Vec<Vec<u8>>,
    /// All 96 columns, to hand out again.
    pub columns: Vec<Vec<u8>>,
}

/// All items and all columns from any 32. The result is sealed again and
/// compared, so a false column among them cannot pass, but is not named:
/// check each with [`Seal::check_column`] to find it.
pub fn restore(seal: &Seal, held: &[(u8, &[u8])]) -> Result<Restored> {
    if seal.len == 0 {
        return Ok(Restored {
            items: Vec::new(),
            columns: vec![Vec::new(); COLUMNS],
        });
    }
    let (names, have) = enough(seal, held)?;
    let columns: Vec<Vec<u8>> = (0..COLUMNS as u8)
        .map(|to| weights(&names, to).and_then(|w| combine(&w, &have)))
        .collect::<Option<_>>()
        .ok_or(Error::NoSuchColumn)?;
    if Seal::of(&columns)? != *seal {
        return Err(Error::NotSealed);
    }
    let items = items(columns.get(..DATA).unwrap_or_default())?;
    Ok(Restored { items, columns })
}

/// Undoes [`crate::cut`] for items laid end to end, some rows at a time.
#[derive(Debug, Default)]
pub struct Uncut {
    stream: Vec<u8>,
}
impl Uncut {
    /// The next rows of the first 32 columns; gives the items now whole.
    pub fn push(&mut self, data: &[Vec<u8>]) -> Result<Vec<Vec<u8>>> {
        let rows = data.first().map_or(0, Vec::len);
        if data.len() != DATA || data.iter().any(|c| c.len() != rows) {
            return Err(Error::NoSuchColumn);
        }
        for row in 0..rows {
            self.stream.extend(data.iter().filter_map(|c| c.get(row)));
        }
        let mut rest = self.stream.as_slice();
        let mut out = Vec::new();
        while let Some((len, body)) = rest.split_first_chunk::<8>() {
            let len = usize::try_from(u64::from_le_bytes(*len))
                .ok()
                .filter(|n| *n <= MAX_ITEM)
                .ok_or(Error::BadContent)?;
            let whole = (len + 8).next_multiple_of(DATA);
            let (Some(item), Some(left)) = (body.get(..len), rest.get(whole..)) else {
                break;
            };
            out.push(item.to_vec());
            rest = left;
        }
        self.stream = rest.to_vec();
        Ok(out)
    }
    /// Nothing may be left over.
    pub fn finish(self) -> Result<()> {
        if self.stream.is_empty() {
            Ok(())
        } else {
            Err(Error::BadContent)
        }
    }
}
/// Far above any block with its proofs; a larger number is rubbish.
const MAX_ITEM: usize = 1 << 26;

fn items(data: &[Vec<u8>]) -> Result<Vec<Vec<u8>>> {
    let mut u = Uncut::default();
    let out = u.push(data)?;
    u.finish()?;
    Ok(out)
}
