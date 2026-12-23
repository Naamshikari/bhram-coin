//! The cost table. One unit is meant to be about ten nanoseconds on an
//! ordinary computer; `tests/cost.rs` measures it.
//!
//! The verifier calls these functions with the largest size each type
//! allows, the interpreter with the sizes it really sees. They grow with
//! every size, so the verifier's sum is never below the interpreter's.

use crate::code::Op;

/// Before any instruction of an action runs.
pub const START: u64 = 500;
pub const IF: u64 = 2;
/// Per round of a loop, besides its body.
pub const ROUND: u64 = 3;

/// `size(i)` is the size in cells of the `i`-th register's value.
/// `frame` is the number of registers of a called function.
pub fn of(op: Op, regs: usize, frame: usize, size: impl Fn(usize) -> u64) -> u64 {
    let n = |i: usize| size(i).saturating_mul(4);
    let all = || {
        (0..regs)
            .map(&size)
            .fold(0u64, u64::saturating_add)
            .saturating_mul(4)
    };
    match op {
        Op::Add | Op::Sub | Op::Mul | Op::Not | Op::Lt | Op::Le => 4,
        Op::DivDown | Op::DivUp | Op::Rem | Op::Shl | Op::Shr => 6,
        Op::Widen | Op::Narrow | Op::Units | Op::ToAmount => 4,
        Op::MulDivDown | Op::MulDivUp => 12,
        Op::Sqrt => 40,
        // Equality of two values of one type.
        Op::Eq => 4 + n(1).min(n(2)),
        Op::Copy => 4 + n(1),
        Op::Move => 4,
        // SHA3 takes 136 bytes at a time, a cell is 32.
        Op::Sha3 => 200 + size(1).saturating_mul(40),
        Op::Len | Op::ByteAt => 4,
        Op::Get | Op::GetField => 4 + n(0),
        Op::Set => 4 + n(2),
        Op::Push => 6 + n(1),
        Op::SetField => 4 + n(1),
        Op::RemoveAt => 4 + n(0),
        Op::Pack => 8 + all(),
        Op::Now | Op::SelfId | Op::Supply => 4,
        Op::Signed => 40,
        Op::Paid | Op::PaidFor | Op::PaidInto => 150,
        Op::ValueOf | Op::Take | Op::Put | Op::Zero | Op::Discard => 6,
        Op::Mint | Op::Burn | Op::Retire => 10,
        // A note in the ledger, its hash and its place in the tree.
        Op::Pay => 3_000,
        // The same, and the work of the contract it may go into.
        Op::PayInto => 3_000 + crate::fees::DOOR_COST,
        Op::Owe => 30,
        Op::Settle => 3_200,
        Op::MapHas => 1_000,
        Op::MapGet => 1_000 + n(0) * 2,
        Op::MapPut => 4_000 + n(1) * 2,
        Op::MapDel => 4_000,
        Op::Check => 2,
        Op::Stop | Op::Keep | Op::Close => 1,
        Op::Call => 20 + frame as u64 + all(),
        Op::Return => 4 + all(),
    }
}

/// A literal of this many bytes.
pub fn literal(bytes: usize) -> u64 {
    6 + bytes as u64
}
