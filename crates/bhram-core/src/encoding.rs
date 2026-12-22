//! Canonical binary encoding.
//!
//! Integers are fixed-width little-endian, lengths are `u32`, options
//! and enums carry a one-byte tag. Each value has exactly one encoding,
//! and decoding accepts exactly that one: unknown tags, lengths over
//! the limit, short input and trailing bytes are errors. Memory is only
//! reserved for bytes that are really there.

use crate::error::{CoreError, Result};
use alloc::vec::Vec;

pub trait Encode {
    fn encode(&self, out: &mut Vec<u8>);

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode(&mut out);
        out
    }
}

pub trait Decode: Sized {
    /// Largest whole encoding [`Decode::from_bytes`] looks at.
    const MAX_BYTES: usize;

    /// Read one value; may leave input for the next one.
    fn decode(r: &mut Reader<'_>) -> Result<Self>;

    /// Decode a complete message: the value and nothing after it.
    fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > Self::MAX_BYTES {
            return Err(CoreError::TooLarge("message"));
        }
        let mut r = Reader::new(bytes);
        let value = Self::decode(&mut r)?;
        if r.remaining() != 0 {
            return Err(CoreError::TrailingBytes);
        }
        Ok(value)
    }
}

#[derive(Debug)]
pub struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }
    pub fn remaining(&self) -> usize {
        self.rest.len()
    }
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (head, tail) = self.rest.split_at_checked(n).ok_or(CoreError::Truncated)?;
        self.rest = tail;
        Ok(head)
    }
    pub fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let (head, tail) = self
            .rest
            .split_first_chunk::<N>()
            .ok_or(CoreError::Truncated)?;
        self.rest = tail;
        Ok(*head)
    }
    pub fn u8(&mut self) -> Result<u8> {
        self.array::<1>().map(|[b]| b)
    }
    pub fn u16(&mut self) -> Result<u16> {
        self.array().map(u16::from_le_bytes)
    }
    pub fn u32(&mut self) -> Result<u32> {
        self.array().map(u32::from_le_bytes)
    }
    pub fn u64(&mut self) -> Result<u64> {
        self.array().map(u64::from_le_bytes)
    }
    pub fn bool(&mut self) -> Result<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(CoreError::Invalid("boolean")),
        }
    }
    /// `u32` count, at most `max`.
    pub fn length(&mut self, max: usize, what: &'static str) -> Result<usize> {
        let n = usize::try_from(self.u32()?).map_err(|_| CoreError::TooLarge(what))?;
        if n > max {
            return Err(CoreError::TooLarge(what));
        }
        Ok(n)
    }
    pub fn bytes(&mut self, max: usize, what: &'static str) -> Result<Vec<u8>> {
        let n = self.length(max, what)?;
        Ok(self.take(n)?.to_vec())
    }
    pub fn list<T: Decode>(&mut self, max: usize, what: &'static str) -> Result<Vec<T>> {
        let n = self.length(max, what)?;
        // Every element is at least one byte, so a count beyond the
        // remaining input is refused before any element is read.
        if n > self.remaining() {
            return Err(CoreError::Truncated);
        }
        let mut out = Vec::new();
        for _ in 0..n {
            out.push(T::decode(self)?);
        }
        Ok(out)
    }
    pub fn option<T: Decode>(&mut self) -> Result<Option<T>> {
        Ok(if self.bool()? {
            Some(T::decode(self)?)
        } else {
            None
        })
    }
}

pub fn put_length(out: &mut Vec<u8>, n: usize) {
    // In-memory lists are bounded by the limits in `params`, far below
    // u32. A longer one saturates and then cannot decode, rather than
    // wrapping into a different valid length.
    out.extend_from_slice(&u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes());
}
pub fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put_length(out, bytes.len());
    out.extend_from_slice(bytes);
}
pub fn put_list<T: Encode>(out: &mut Vec<u8>, items: &[T]) {
    put_length(out, items.len());
    for item in items {
        item.encode(out);
    }
}
pub fn put_option<T: Encode>(out: &mut Vec<u8>, item: &Option<T>) {
    match item {
        None => out.push(0),
        Some(v) => {
            out.push(1);
            v.encode(out);
        }
    }
}

macro_rules! int_codec {
    ($($t:ident),*) => {$(
        impl Encode for $t {
            fn encode(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
        }
        impl Decode for $t {
            const MAX_BYTES: usize = core::mem::size_of::<$t>();
            fn decode(r: &mut Reader<'_>) -> Result<Self> {
                r.$t()
            }
        }
    )*};
}
int_codec!(u8, u16, u32, u64);
