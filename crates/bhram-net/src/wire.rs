//! Bytes on a link: `kind (1) | length (4, little endian) | body`.
//! The length is checked against the kind before anything is reserved.
use crate::addr::PeerAddr;
use crate::link::Reader;
use bytes::{BufMut, Bytes, BytesMut};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use tokio::io::AsyncReadExt;

/// The largest transaction the core accepts.
pub const MAX_TX: usize = bhram_core::params::MAX_TX_BYTES;
/// A full block with the signatures of a full validator set.
pub const MAX_CONSENSUS: usize = bhram_core::params::MAX_BLOCK_BYTES
    + <bhram_core::Commit as bhram_core::Decode>::MAX_BYTES
    // What a closing record booked travels with its block.
    + 16 * 1024 * 1024
    + 64 * 1024;
pub const MAX_REQUEST: usize = 4 * 1024;
pub const MAX_RESPONSE: usize = 8 * 1024 * 1024;
const MAX_CONTROL: usize = 32 * 1024;
/// Peers told about in one message.
pub const MAX_TOLD: usize = 32;

/// First byte of each one-way stream.
pub const STREAM_CONSENSUS: u8 = 1;
pub const STREAM_GOSSIP: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Status,
    Peers,
    Tx,
    /// A payment on its quiet first leg; see `stem.rs`.
    StemTx,
    Consensus,
}
impl Kind {
    fn byte(self) -> u8 {
        match self {
            Kind::Status => 1,
            Kind::Peers => 2,
            Kind::Tx => 3,
            Kind::Consensus => 4,
            Kind::StemTx => 5,
        }
    }
    fn parse(b: u8, stream: u8) -> Option<Self> {
        match (stream, b) {
            (STREAM_GOSSIP, 1) => Some(Kind::Status),
            (STREAM_GOSSIP, 2) => Some(Kind::Peers),
            (STREAM_GOSSIP, 3) => Some(Kind::Tx),
            (STREAM_GOSSIP, 5) => Some(Kind::StemTx),
            (STREAM_CONSENSUS, 4) => Some(Kind::Consensus),
            _ => None,
        }
    }
    pub fn max(self) -> usize {
        match self {
            Kind::Status | Kind::Peers => MAX_CONTROL,
            Kind::Tx | Kind::StemTx => MAX_TX,
            Kind::Consensus => MAX_CONSENSUS,
        }
    }
}

/// What a peer says about itself. Only ever a hint about whom to ask
/// for blocks: a false height costs the liar its score and changes
/// nothing else (N1, N3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub height: u64,
    pub hash: [u8; 32],
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Told {
    pub me: PeerAddr,
    pub others: Vec<PeerAddr>,
}

pub fn frame(kind: Kind, body: &[u8]) -> Option<Bytes> {
    if body.len() > kind.max() {
        return None;
    }
    let mut out = BytesMut::with_capacity(body.len().saturating_add(5));
    out.put_u8(kind.byte());
    out.put_u32_le(u32::try_from(body.len()).ok()?);
    out.put_slice(body);
    Some(out.freeze())
}
pub fn encode<T: Serialize>(kind: Kind, value: &T) -> Option<Bytes> {
    frame(kind, &postcard::to_stdvec(value).ok()?)
}
/// Exact decode: leftover bytes are an error.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Option<T> {
    match postcard::take_from_bytes(bytes) {
        Ok((v, [])) => Some(v),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReadFail {
    /// The link ended.
    Closed,
    /// The peer broke the rules.
    Malformed,
}

pub async fn read_header(r: &mut Reader, stream: u8) -> Result<(Kind, usize), ReadFail> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head).await.map_err(|_| ReadFail::Closed)?;
    let [k, a, b, c, d] = head;
    let kind = Kind::parse(k, stream).ok_or(ReadFail::Malformed)?;
    let len = usize::try_from(u32::from_le_bytes([a, b, c, d])).map_err(|_| ReadFail::Malformed)?;
    if len > kind.max() {
        return Err(ReadFail::Malformed);
    }
    Ok((kind, len))
}
pub async fn read_body(r: &mut Reader, len: usize) -> Result<Bytes, ReadFail> {
    // Grows as data arrives; an announced length reserves nothing.
    let mut out = BytesMut::new();
    let mut part = r.take(u64::try_from(len).unwrap_or(0));
    while out.len() < len {
        match part.read_buf(&mut out).await {
            Ok(n) if n > 0 => {}
            _ => return Err(ReadFail::Closed),
        }
    }
    Ok(out.freeze())
}
/// Read to the end of the stream, refusing more than `max` bytes.
pub async fn read_all(r: Reader, max: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let limit = u64::try_from(max).ok()?.checked_add(1)?;
    r.take(limit).read_to_end(&mut out).await.ok()?;
    (out.len() <= max).then_some(out)
}
/// An answer carries its length, so a cut-off one is never mistaken for
/// a short one.
pub async fn read_answer(mut r: Reader) -> Option<Vec<u8>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).await.ok()?;
    let len = usize::try_from(u32::from_le_bytes(len)).ok()?;
    if len > MAX_RESPONSE {
        return None;
    }
    read_all(r, len).await.filter(|a| a.len() == len)
}
