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

/// Undo [`crate::cut`] for items laid end to end.
fn items(data: &[Vec<u8>]) -> Result<Vec<Vec<u8>>> {
    let rows = data.first().map_or(0, Vec::len);
    let mut stream = Vec::with_capacity(rows.saturating_mul(DATA));
    for row in 0..rows {
        stream.extend(data.iter().filter_map(|c| c.get(row)));
    }
    let mut rest = stream.as_slice();
    let mut out = Vec::new();
    while !rest.is_empty() {
        let (len, body) = rest.split_first_chunk::<8>().ok_or(Error::BadContent)?;
        let len = usize::try_from(u64::from_le_bytes(*len)).map_err(|_| Error::BadContent)?;
        out.push(body.get(..len).ok_or(Error::BadContent)?.to_vec());
        // `len` fits into what is there, so this cannot overflow.
        let whole = (len + 8).next_multiple_of(DATA);
        rest = rest.get(whole..).ok_or(Error::BadContent)?;
    }
    Ok(out)
}
