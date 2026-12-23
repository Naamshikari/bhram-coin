//! Instructions and their encoding.
//!
//! Code works on numbered registers, each with a fixed type. Blocks
//! nest; there are no jumps. `d` below is the register written.

use crate::types::DResult;
use crate::*;
use bhram_core::encoding::put_length;
use bhram_core::{CoreError, Encode, Reader};

pub type Reg = u16;
pub type Block = Vec<Instr>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Instr {
    /// `imm` and the number of registers mean what [`Op`] says.
    Op {
        op: Op,
        imm: u16,
        regs: Vec<Reg>,
    },
    /// A literal, encoded as the register's type; `raw` is that
    /// encoding.
    Const {
        d: Reg,
        raw: Vec<u8>,
    },
    If {
        cond: Reg,
        yes: Block,
        no: Block,
    },
    /// Runs `body` with `i` = 0, 1, ... below the value of `count`,
    /// which is read once. A count above `max` stops the program.
    Loop {
        i: Reg,
        count: Reg,
        max: u32,
        body: Block,
    },
}

macro_rules! ops {
    ($($(#[$doc:meta])* $name:ident = $n:literal, $imm:literal, $regs:expr;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(u8)]
        pub enum Op { $($(#[$doc])* $name = $n),* }
        impl Op {
            pub const ALL: &'static [Op] = &[$(Op::$name),*];
            pub fn from_u8(n: u8) -> Option<Self> {
                match n { $($n => Some(Self::$name),)* _ => None }
            }
            /// Whether `imm` is used; an unused one must be 0 and is
            /// not encoded.
            pub fn has_imm(self) -> bool {
                match self { $(Self::$name => $imm),* }
            }
            /// Fixed number of registers, or `None` when it depends.
            pub fn arity(self) -> Option<usize> {
                match self { $(Self::$name => $regs),* }
            }
        }
    };
}
ops! {
    // ---- numbers: every result is checked, none wraps ----
    /// d, a, b
    Add = 1, false, Some(3);
    Sub = 2, false, Some(3);
    Mul = 3, false, Some(3);
    DivDown = 4, false, Some(3);
    DivUp = 5, false, Some(3);
    Rem = 6, false, Some(3);
    /// d, a, b, c: a * b / c with a full-width product.
    MulDivDown = 7, false, Some(4);
    MulDivUp = 8, false, Some(4);
    /// d, a, n. Stops if a set bit would be cut off.
    Shl = 9, false, Some(3);
    /// d, a, n. Rounds down by 2^n; n must be below the width.
    Shr = 10, false, Some(3);
    /// Int to Wide.
    Widen = 11, false, Some(2);
    /// Wide to Int; stops if it does not fit.
    Narrow = 12, false, Some(2);
    /// Amount to Int.
    Units = 13, false, Some(2);
    /// Int to Amount.
    ToAmount = 14, false, Some(2);
    /// Rounded down.
    Sqrt = 15, false, Some(2);
    /// d, a, b
    Eq = 16, false, Some(3);
    Lt = 17, false, Some(3);
    Le = 18, false, Some(3);
    Not = 19, false, Some(2);
    // ---- data ----
    /// d, a: data only.
    Copy = 20, false, Some(2);
    /// d, a: linear only; `a` is empty afterwards.
    Move = 21, false, Some(2);
    /// SHA3-256 of the bytes.
    Sha3 = 22, false, Some(2);
    /// Elements of a list or bytes.
    Len = 23, false, Some(2);
    /// d, bytes, i
    ByteAt = 24, false, Some(3);
    /// d, list, i
    Get = 25, false, Some(3);
    /// list, i, value
    Set = 26, false, Some(3);
    /// list, value; stops when the list is full.
    Push = 27, false, Some(2);
    /// list, i; later elements move up.
    RemoveAt = 28, false, Some(2);
    /// d, one register per field
    Pack = 29, false, None;
    /// d, struct; imm = field
    GetField = 30, true, Some(2);
    /// struct, value; imm = field
    SetField = 31, true, Some(2);
    // ---- facts about this call ----
    /// Block time.
    Now = 32, false, Some(1);
    /// d, key: did this key sign, and was its signature lent to this
    /// call?
    Signed = 33, false, Some(2);
    /// This contract's id.
    SelfId = 34, false, Some(1);
    /// d: Amount of an own asset.
    Supply = 35, false, Some(1);
    /// d: Amount, key: paid so far in this call without a tag.
    Paid = 36, false, Some(2);
    /// d: Amount, key, tag
    PaidFor = 37, false, Some(3);
    /// d: Amount, hash, key: handed over so far in this call for the
    /// contract of that number, or for the key if it took nothing. `Paid`
    /// does not count it: who gets it depends on whose contract that is.
    PaidInto = 38, false, Some(3);
    // ---- coins ----
    /// d: Amount, coin. Looks without using it up.
    ValueOf = 40, false, Some(2);
    /// d: Coin, coin, amount. The second keeps the rest.
    Take = 41, false, Some(3);
    /// coin, other. The first grows, the other is used up.
    Put = 42, false, Some(2);
    /// d: an empty coin.
    Zero = 43, false, Some(1);
    /// Uses up an empty coin; stops if it is not empty.
    Discard = 44, false, Some(1);
    /// d: Coin, right, amount
    Mint = 45, false, Some(3);
    /// Uses up the coin; the supply shrinks.
    Burn = 46, false, Some(1);
    /// Uses up the right: nobody can ever mint this asset again.
    Retire = 47, false, Some(1);
    /// coin, key
    Pay = 48, false, Some(2);
    /// d: Owed, key, amount, tag. A debt that must be settled in this
    /// call.
    Owe = 49, false, Some(4);
    /// owed, coin of exactly that amount. Each tag once per call.
    Settle = 50, false, Some(2);
    /// coin, key, hash: like `Pay`, but the coin goes into the contract of
    /// that number if it takes it.
    PayInto = 51, false, Some(3);
    // ---- maps; imm = map ----
    /// d: Bool, key
    MapHas = 52, true, Some(2);
    /// d, key; stops if absent.
    MapGet = 53, true, Some(2);
    /// key, value
    MapPut = 54, true, Some(2);
    /// key; stops if absent.
    MapDel = 55, true, Some(1);
    // ---- control ----
    /// condition; imm = message
    Check = 56, true, Some(1);
    /// Stops; imm = message. Nothing may follow.
    Stop = 57, true, Some(0);
    /// arguments then results; imm = function
    Call = 58, true, None;
    /// The results. Ends a function.
    Return = 59, false, None;
    /// Ends an action; the contract lives on.
    Keep = 60, false, Some(0);
    /// Ends an action and the contract; it must hold nothing.
    Close = 61, false, Some(0);
}

const CONST: u8 = 0;
const IF: u8 = 62;
const LOOP: u8 = 63;
/// Largest literal.
pub const MAX_CONST_BYTES: usize = 1024;

pub(crate) trait EncodeBlock {
    fn encode(&self, o: &mut Vec<u8>);
}
impl EncodeBlock for Block {
    fn encode(&self, o: &mut Vec<u8>) {
        put_length(o, self.len());
        for i in self {
            match i {
                Instr::Op { op, imm, regs } => {
                    o.push(*op as u8);
                    if op.has_imm() {
                        imm.encode(o);
                    }
                    if op.arity().is_none() {
                        o.push(u8::try_from(regs.len()).unwrap_or(u8::MAX));
                    }
                    regs.iter().for_each(|r| r.encode(o));
                }
                Instr::Const { d, raw } => {
                    o.push(CONST);
                    d.encode(o);
                    bhram_core::encoding::put_bytes(o, raw);
                }
                Instr::If { cond, yes, no } => {
                    o.push(IF);
                    cond.encode(o);
                    yes.encode(o);
                    no.encode(o);
                }
                Instr::Loop {
                    i,
                    count,
                    max,
                    body,
                } => {
                    o.push(LOOP);
                    i.encode(o);
                    count.encode(o);
                    max.encode(o);
                    body.encode(o);
                }
            }
        }
    }
}

/// `budget` counts down over the whole package.
pub(crate) fn decode_block(r: &mut Reader<'_>, depth: usize, budget: &mut usize) -> DResult<Block> {
    let depth = depth
        .checked_sub(1)
        .ok_or(CoreError::TooLarge("block depth"))?;
    let n = r.length(MAX_INSTRS, "instructions")?;
    let mut v = Vec::new();
    for _ in 0..n {
        *budget = budget
            .checked_sub(1)
            .ok_or(CoreError::TooLarge("instructions"))?;
        v.push(match r.u8()? {
            CONST => Instr::Const {
                d: r.u16()?,
                raw: r.bytes(MAX_CONST_BYTES, "literal")?,
            },
            IF => Instr::If {
                cond: r.u16()?,
                yes: decode_block(r, depth, budget)?,
                no: decode_block(r, depth, budget)?,
            },
            LOOP => Instr::Loop {
                i: r.u16()?,
                count: r.u16()?,
                max: r.u32()?,
                body: decode_block(r, depth, budget)?,
            },
            n => {
                let op = Op::from_u8(n).ok_or(CoreError::Invalid("instruction"))?;
                let imm = if op.has_imm() { r.u16()? } else { 0 };
                let count = match op.arity() {
                    Some(n) => n,
                    None => usize::from(r.u8()?),
                };
                let mut regs = Vec::with_capacity(count);
                for _ in 0..count {
                    regs.push(r.u16()?);
                }
                Instr::Op { op, imm, regs }
            }
        });
    }
    Ok(v)
}
