//! What two nodes say to each other about pieces: one question, one
//! answer. Answers are untrusted until checked against a seal.

use bhram_core::encoding::{put_bytes, put_list};
use bhram_core::{CoreError, Decode, Encode, Hash32, Reader};
use bhram_ledger::duty::Lane;
use bhram_pieces::{CellProof, COLUMNS, PART_BYTES};

/// A neighbour's name in the network.
pub type Peer = [u8; 32];

/// First byte of every question about pieces, so that a node may have
/// questions of other kinds beside them.
const TOPIC: u8 = 0x50;
/// Epochs in one [`Question::Have`].
pub(crate) const EPOCHS: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Question {
    /// What do you keep of these epochs, named by their first heights?
    Have(Vec<u64>),
    /// Prove cell number `cell` in each of these columns.
    Show {
        lane: Lane,
        epoch: u64,
        columns: u128,
        cell: u64,
    },
    /// One part of a column. `pass`: ask your own neighbours if you do not
    /// keep it.
    Part {
        lane: Lane,
        epoch: u64,
        column: u8,
        part: u32,
        pass: bool,
    },
}
fn lane(r: &mut Reader<'_>) -> bhram_core::Result<Lane> {
    let n = usize::from(r.u8()?);
    Lane::ALL.get(n).copied().ok_or(CoreError::Invalid("lane"))
}
impl Encode for Question {
    fn encode(&self, o: &mut Vec<u8>) {
        o.push(TOPIC);
        match self {
            Self::Have(epochs) => {
                o.push(0);
                put_list(o, epochs);
            }
            Self::Show {
                lane,
                epoch,
                columns,
                cell,
            } => {
                o.extend([1, *lane as u8]);
                epoch.encode(o);
                o.extend(columns.to_le_bytes());
                cell.encode(o);
            }
            Self::Part {
                lane,
                epoch,
                column,
                part,
                pass,
            } => {
                o.extend([2, *lane as u8]);
                epoch.encode(o);
                o.push(*column);
                part.encode(o);
                o.push(u8::from(*pass));
            }
        }
    }
}
impl Decode for Question {
    const MAX_BYTES: usize = 6 + 8 * EPOCHS;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        if r.u8()? != TOPIC {
            return Err(CoreError::Invalid("topic"));
        }
        Ok(match r.u8()? {
            0 => Self::Have(r.list(EPOCHS, "epochs")?),
            1 => Self::Show {
                lane: lane(r)?,
                epoch: r.u64()?,
                columns: u128::from_le_bytes(r.array()?),
                cell: r.u64()?,
            },
            2 => Self::Part {
                lane: lane(r)?,
                epoch: r.u64()?,
                column: r.u8()?,
                part: r.u32()?,
                pass: r.bool()?,
            },
            _ => return Err(CoreError::Invalid("question")),
        })
    }
}

/// Columns kept of one epoch, records and proofs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Kept(pub [u128; 2]);
impl Kept {
    pub fn of(&self, lane: Lane) -> u128 {
        self.0.get(lane as usize).copied().unwrap_or(0)
    }
}
impl Encode for Kept {
    fn encode(&self, o: &mut Vec<u8>) {
        for m in self.0 {
            o.extend(m.to_le_bytes());
        }
    }
}
impl Decode for Kept {
    const MAX_BYTES: usize = 32;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self([
            u128::from_le_bytes(r.array()?),
            u128::from_le_bytes(r.array()?),
        ]))
    }
}

/// Answer to [`Question::Have`], in the same order.
pub(crate) struct Lists(pub Vec<Kept>);
impl Encode for Lists {
    fn encode(&self, o: &mut Vec<u8>) {
        put_list(o, &self.0);
    }
}
impl Decode for Lists {
    const MAX_BYTES: usize = 4 + 32 * EPOCHS;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        r.list(EPOCHS, "epochs").map(Self)
    }
}
/// Answer to [`Question::Show`]: one cell for each column asked, in order.
pub(crate) struct Shown(pub Vec<CellProof>);
impl Encode for Shown {
    fn encode(&self, o: &mut Vec<u8>) {
        put_list(o, &self.0);
    }
}
impl Decode for Shown {
    const MAX_BYTES: usize = 4 + COLUMNS * CellProof::MAX_BYTES;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        r.list(COLUMNS, "cells").map(Self)
    }
}
/// Answer to [`Question::Part`].
pub(crate) struct Part {
    pub bytes: Vec<u8>,
    pub beside: Vec<Hash32>,
}
impl Encode for Part {
    fn encode(&self, o: &mut Vec<u8>) {
        put_bytes(o, &self.bytes);
        put_list(o, &self.beside);
    }
}
impl Decode for Part {
    const MAX_BYTES: usize = 8 + PART_BYTES + 8 * 32;
    fn decode(r: &mut Reader<'_>) -> bhram_core::Result<Self> {
        Ok(Self {
            bytes: r.bytes(PART_BYTES, "part")?,
            beside: r.list(8, "path")?,
        })
    }
}
