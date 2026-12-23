//! Types, values and packages, and their one encoding each.

use crate::code::{decode_block, Block, EncodeBlock};
use crate::*;
use bhram_core::encoding::{put_bytes, put_length};
use bhram_core::hash::tagged_hash;
use bhram_core::{CoreError, Encode, Reader};

pub(crate) type DResult<T> = std::result::Result<T, CoreError>;

/// `Amount`, `Coin`, `Right` and `Owed` carry the index of an asset in
/// [`Package::assets`]; `Enum` and `Struct` the index of a definition.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Type {
    Bool,
    /// Unsigned 64-bit.
    Int,
    /// Unsigned 128-bit.
    Wide,
    /// Unix milliseconds.
    Time,
    /// Commitment to an owner's public keys: who can sign.
    Key,
    Hash,
    /// At most this many bytes.
    Bytes(u16),
    Amount(u8),
    Enum(u8),
    Struct(u8),
    /// At most this many elements.
    List(Box<Type>, u16),
    // Linear from here on: never copied, never dropped, never stored
    // inside another value.
    Coin(u8),
    Right(u8),
    Owed(u8),
}
impl Type {
    pub fn linear(&self) -> bool {
        matches!(self, Self::Coin(_) | Self::Right(_) | Self::Owed(_))
    }
    pub fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Self::Bool => o.push(0),
            Self::Int => o.push(1),
            Self::Wide => o.push(2),
            Self::Time => o.push(3),
            Self::Key => o.push(4),
            Self::Hash => o.push(5),
            Self::Bytes(n) => {
                o.push(6);
                n.encode(o);
            }
            Self::Amount(a) => o.extend([7, *a]),
            Self::Enum(i) => o.extend([8, *i]),
            Self::Struct(i) => o.extend([9, *i]),
            Self::List(t, n) => {
                o.push(10);
                n.encode(o);
                t.encode(o);
            }
            Self::Coin(a) => o.extend([11, *a]),
            Self::Right(a) => o.extend([12, *a]),
            Self::Owed(a) => o.extend([13, *a]),
        }
    }
    fn decode(r: &mut Reader<'_>, depth: u32) -> DResult<Self> {
        Ok(match r.u8()? {
            0 => Self::Bool,
            1 => Self::Int,
            2 => Self::Wide,
            3 => Self::Time,
            4 => Self::Key,
            5 => Self::Hash,
            6 => Self::Bytes(r.u16()?),
            7 => Self::Amount(r.u8()?),
            8 => Self::Enum(r.u8()?),
            9 => Self::Struct(r.u8()?),
            10 => {
                let next = depth
                    .checked_sub(1)
                    .ok_or(CoreError::TooLarge("type depth"))?;
                let n = r.u16()?;
                Self::List(Box::new(Self::decode(r, next)?), n)
            }
            11 => Self::Coin(r.u8()?),
            12 => Self::Right(r.u8()?),
            13 => Self::Owed(r.u8()?),
            _ => return Err(CoreError::Invalid("type")),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Bool(bool),
    Int(u64),
    Wide(u128),
    Time(u64),
    Key([u8; 32]),
    Hash([u8; 32]),
    Bytes(Vec<u8>),
    Amount(u64),
    Enum(u8),
    Struct(Vec<Value>),
    List(Vec<Value>),
    Coin {
        asset: u8,
        amount: u64,
    },
    Right(u8),
    Owed {
        asset: u8,
        to: [u8; 32],
        amount: u64,
        tag: Vec<u8>,
    },
}
impl Value {
    /// Size in cells of 32 bytes; never more than [`Sizes::cells`] of its
    /// type.
    pub fn cells(&self) -> u64 {
        match self {
            Self::Bytes(b) => 1 + (b.len() as u64).div_ceil(32),
            Self::Struct(v) | Self::List(v) => 1 + v.iter().map(Self::cells).sum::<u64>(),
            Self::Owed { .. } => 4,
            _ => 1,
        }
    }
    /// The encoding is directed by the type, which is not repeated.
    pub fn encode(&self, o: &mut Vec<u8>) {
        match self {
            Self::Bool(b) => o.push(u8::from(*b)),
            Self::Int(n) | Self::Time(n) | Self::Amount(n) => n.encode(o),
            Self::Wide(n) => o.extend(n.to_le_bytes()),
            Self::Key(k) | Self::Hash(k) => o.extend(k),
            Self::Bytes(b) => put_bytes(o, b),
            Self::Enum(n) => o.push(*n),
            Self::Struct(v) => v.iter().for_each(|x| x.encode(o)),
            Self::List(v) => {
                put_length(o, v.len());
                v.iter().for_each(|x| x.encode(o));
            }
            // As an argument, a coin is the amount to take from the
            // transaction's purse. Coins are not stored this way.
            Self::Coin { amount, .. } => amount.encode(o),
            Self::Right(_) | Self::Owed { .. } => {}
        }
    }
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut o = Vec::new();
        self.encode(&mut o);
        o
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asset {
    /// BHRAM itself.
    Native,
    /// Created with the contract; only this contract can mint it.
    Own {
        symbol: String,
        decimals: u8,
        cap: u64,
    },
    /// Chosen when a contract is created.
    Param { name: String },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub ty: Type,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumDef {
    pub name: String,
    pub variants: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructDef {
    pub name: String,
    pub fields: Vec<Field>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapDef {
    pub name: String,
    pub key: Type,
    pub value: Type,
}
/// Declared at birth or never possible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upgrade {
    /// The term, a `Key`, whose owner may announce new code.
    pub by: u8,
    pub delay_ms: u64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Func {
    pub name: String,
    pub effects: u8,
    pub params: Vec<Field>,
    pub results: Vec<Type>,
    /// Registers after the fixed ones.
    pub locals: Vec<Type>,
    pub body: Block,
    /// Worst case, checked against the verifier's own count.
    pub cost: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub enums: Vec<EnumDef>,
    pub structs: Vec<StructDef>,
    pub assets: Vec<Asset>,
    /// Fixed at creation.
    pub terms: Vec<Field>,
    pub state: Vec<Field>,
    pub maps: Vec<MapDef>,
    /// Coins and mint rights the contract keeps between calls.
    pub holds: Vec<Field>,
    pub upgrade: Option<Upgrade>,
    /// What a failed check says.
    pub messages: Vec<String>,
    /// Promises in the author's words, for people to read. The code
    /// that checks them is part of the actions.
    pub claims: Vec<String>,
    pub funcs: Vec<Func>,
    pub create: Func,
    pub actions: Vec<Func>,
}

fn text(r: &mut Reader<'_>, max: usize) -> DResult<String> {
    let b = r.bytes(max, "text")?;
    if b.iter().any(|c| !(b' '..=b'~').contains(c)) {
        return Err(CoreError::Invalid("text"));
    }
    String::from_utf8(b).map_err(|_| CoreError::Invalid("text"))
}
/// Letters, digits and `_`, not starting with a digit.
pub fn is_name(s: &str) -> bool {
    s.len() <= MAX_NAME_BYTES
        && s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
fn name(r: &mut Reader<'_>) -> DResult<String> {
    let s = text(r, MAX_NAME_BYTES)?;
    if !is_name(&s) {
        return Err(CoreError::Invalid("name"));
    }
    Ok(s)
}
fn put_text(o: &mut Vec<u8>, s: &str) {
    put_bytes(o, s.as_bytes());
}
fn list<T>(
    r: &mut Reader<'_>,
    max: usize,
    what: &'static str,
    mut f: impl FnMut(&mut Reader<'_>) -> DResult<T>,
) -> DResult<Vec<T>> {
    let n = r.length(max, what)?;
    let mut v = Vec::new();
    for _ in 0..n {
        v.push(f(r)?);
    }
    Ok(v)
}
fn put_all<T>(o: &mut Vec<u8>, v: &[T], f: impl Fn(&mut Vec<u8>, &T)) {
    put_length(o, v.len());
    v.iter().for_each(|x| f(o, x));
}
fn ty(r: &mut Reader<'_>) -> DResult<Type> {
    Type::decode(r, MAX_TYPE_DEPTH)
}
fn field(r: &mut Reader<'_>) -> DResult<Field> {
    Ok(Field {
        name: name(r)?,
        ty: ty(r)?,
    })
}
fn put_field(o: &mut Vec<u8>, f: &Field) {
    put_text(o, &f.name);
    f.ty.encode(o);
}

impl Func {
    fn encode(&self, o: &mut Vec<u8>) {
        put_text(o, &self.name);
        o.push(self.effects);
        self.cost.encode(o);
        put_all(o, &self.params, put_field);
        put_all(o, &self.results, |o, t| t.encode(o));
        put_all(o, &self.locals, |o, t| t.encode(o));
        self.body.encode(o);
    }
    fn decode(r: &mut Reader<'_>, budget: &mut usize) -> DResult<Self> {
        Ok(Self {
            name: name(r)?,
            effects: r.u8()?,
            cost: r.u64()?,
            params: list(r, MAX_PARAMS, "parameters", field)?,
            results: list(r, MAX_RESULTS, "results", ty)?,
            locals: list(r, MAX_REGS, "registers", ty)?,
            body: decode_block(r, MAX_BLOCK_DEPTH, budget)?,
        })
    }
}

impl Package {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut o = Vec::new();
        CORE_VERSION.encode(&mut o);
        put_text(&mut o, &self.name);
        put_all(&mut o, &self.enums, |o, e| {
            put_text(o, &e.name);
            put_all(o, &e.variants, |o, v| put_text(o, v));
        });
        put_all(&mut o, &self.structs, |o, s| {
            put_text(o, &s.name);
            put_all(o, &s.fields, put_field);
        });
        put_all(&mut o, &self.assets, |o, a| match a {
            Asset::Native => o.push(0),
            Asset::Own {
                symbol,
                decimals,
                cap,
            } => {
                o.push(1);
                put_text(o, symbol);
                o.push(*decimals);
                cap.encode(o);
            }
            Asset::Param { name } => {
                o.push(2);
                put_text(o, name);
            }
        });
        put_all(&mut o, &self.terms, put_field);
        put_all(&mut o, &self.state, put_field);
        put_all(&mut o, &self.maps, |o, m| {
            put_text(o, &m.name);
            m.key.encode(o);
            m.value.encode(o);
        });
        put_all(&mut o, &self.holds, put_field);
        match &self.upgrade {
            None => o.push(0),
            Some(u) => {
                o.extend([1, u.by]);
                u.delay_ms.encode(&mut o);
            }
        }
        put_all(&mut o, &self.messages, |o, s| put_text(o, s));
        put_all(&mut o, &self.claims, |o, s| put_text(o, s));
        put_all(&mut o, &self.funcs, |o, f| f.encode(o));
        self.create.encode(&mut o);
        put_all(&mut o, &self.actions, |o, f| f.encode(o));
        o
    }

    /// Only the shape is checked here; use [`verify()`] before trusting it.
    pub fn from_bytes(bytes: &[u8]) -> DResult<Self> {
        if bytes.len() > MAX_PACKAGE_BYTES {
            return Err(CoreError::TooLarge("package"));
        }
        let r = &mut Reader::new(bytes);
        if r.u16()? != CORE_VERSION {
            return Err(CoreError::Invalid("bytecode version"));
        }
        let mut budget = MAX_INSTRS;
        let p = Self {
            name: name(r)?,
            enums: list(r, MAX_FIELDS, "enums", |r| {
                Ok(EnumDef {
                    name: name(r)?,
                    variants: list(r, MAX_FIELDS, "variants", name)?,
                })
            })?,
            structs: list(r, MAX_FIELDS, "structs", |r| {
                Ok(StructDef {
                    name: name(r)?,
                    fields: list(r, MAX_FIELDS, "fields", field)?,
                })
            })?,
            assets: list(r, MAX_ASSETS, "assets", |r| {
                Ok(match r.u8()? {
                    0 => Asset::Native,
                    1 => Asset::Own {
                        symbol: name(r)?,
                        decimals: r.u8()?,
                        cap: r.u64()?,
                    },
                    2 => Asset::Param { name: name(r)? },
                    _ => return Err(CoreError::Invalid("asset")),
                })
            })?,
            terms: list(r, MAX_FIELDS, "terms", field)?,
            state: list(r, MAX_FIELDS, "state", field)?,
            maps: list(r, MAX_MAPS, "maps", |r| {
                Ok(MapDef {
                    name: name(r)?,
                    key: ty(r)?,
                    value: ty(r)?,
                })
            })?,
            holds: list(r, MAX_FIELDS, "holds", field)?,
            upgrade: if r.bool()? {
                Some(Upgrade {
                    by: r.u8()?,
                    delay_ms: r.u64()?,
                })
            } else {
                None
            },
            messages: list(r, MAX_TEXTS, "messages", |r| text(r, MAX_TEXT_BYTES))?,
            claims: list(r, MAX_TEXTS, "claims", |r| text(r, MAX_TEXT_BYTES))?,
            funcs: list(r, MAX_FUNCS, "functions", |r| Func::decode(r, &mut budget))?,
            create: Func::decode(r, &mut budget)?,
            actions: list(r, MAX_ACTIONS, "actions", |r| Func::decode(r, &mut budget))?,
        };
        if r.remaining() != 0 {
            return Err(CoreError::TrailingBytes);
        }
        Ok(p)
    }

    /// Identity of the code: hash of the encoding.
    pub fn hash(bytes: &[u8]) -> [u8; 32] {
        tagged_hash("program-package", &[bytes])
    }

    /// Work out how large values can get. Linear in the definitions.
    pub fn sizes(&self) -> Sizes {
        let mut s = Sizes(Vec::new());
        for d in &self.structs {
            // A definition may only use earlier ones: `measure` does
            // not find the others.
            let mut sum = Size {
                cells: 1,
                bytes: 0,
                depth: 0,
            };
            for f in &d.fields {
                let m = s.measure(&f.ty);
                sum.cells = sum.cells.saturating_add(m.cells);
                sum.bytes = sum.bytes.saturating_add(m.bytes);
                sum.depth = sum.depth.max(m.depth);
            }
            sum.depth = sum.depth.saturating_add(1);
            s.0.push(sum);
        }
        s
    }

    /// Read one value of a type; every limit in the type is enforced.
    pub fn decode_value(&self, t: &Type, r: &mut Reader<'_>) -> DResult<Value> {
        self.value(t, r, MAX_TYPE_DEPTH)
    }
    fn value(&self, t: &Type, r: &mut Reader<'_>, depth: u32) -> DResult<Value> {
        let deep = || {
            depth
                .checked_sub(1)
                .ok_or(CoreError::TooLarge("type depth"))
        };
        Ok(match t {
            Type::Bool => Value::Bool(r.bool()?),
            Type::Int => Value::Int(r.u64()?),
            Type::Wide => Value::Wide(r.array().map(u128::from_le_bytes)?),
            Type::Time => Value::Time(r.u64()?),
            Type::Key => {
                let k: [u8; 32] = r.array()?;
                // Nobody can be paid there: the network refuses it. If a
                // program could store it, a bidder named "nobody" could
                // make every later payout fail and lock what is held.
                if k == [0; 32] {
                    return Err(CoreError::Invalid("key of nobody"));
                }
                Value::Key(k)
            }
            Type::Hash => Value::Hash(r.array()?),
            Type::Bytes(n) => Value::Bytes(r.bytes(usize::from(*n), "bytes")?),
            Type::Amount(_) => Value::Amount(r.u64()?),
            Type::Enum(i) => {
                let n = r.u8()?;
                let e = self.enums.get(usize::from(*i));
                if e.is_none_or(|e| usize::from(n) >= e.variants.len()) {
                    return Err(CoreError::Invalid("enum value"));
                }
                Value::Enum(n)
            }
            Type::Struct(i) => {
                let d = deep()?;
                let s = self
                    .structs
                    .get(usize::from(*i))
                    .ok_or(CoreError::Invalid("struct"))?;
                let mut v = Vec::new();
                for f in &s.fields {
                    v.push(self.value(&f.ty, r, d)?);
                }
                Value::Struct(v)
            }
            Type::List(t, max) => {
                let d = deep()?;
                let n = r.length(usize::from(*max), "list")?;
                let mut v = Vec::new();
                for _ in 0..n {
                    v.push(self.value(t, r, d)?);
                }
                Value::List(v)
            }
            Type::Coin(a) => Value::Coin {
                asset: *a,
                amount: r.u64()?,
            },
            Type::Right(_) | Type::Owed(_) => return Err(CoreError::Invalid("value")),
        })
    }
    /// Read a whole list of values and nothing after it.
    pub fn decode_values(&self, fields: &[Field], bytes: &[u8]) -> DResult<Vec<Value>> {
        let mut r = Reader::new(bytes);
        let v = fields
            .iter()
            .map(|f| self.decode_value(&f.ty, &mut r))
            .collect::<DResult<Vec<_>>>()?;
        if r.remaining() != 0 {
            return Err(CoreError::TrailingBytes);
        }
        Ok(v)
    }

    pub fn action(&self, name: &str) -> Option<u8> {
        self.actions
            .iter()
            .position(|a| a.name == name)
            .and_then(|i| u8::try_from(i).ok())
    }
}

/// Largest size of a value: in memory, encoded, and how deep it nests.
/// `u64::MAX` for a type that is not valid, which every limit refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub cells: u64,
    pub bytes: u64,
    pub depth: u32,
}
pub struct Sizes(Vec<Size>);
impl Sizes {
    pub fn measure(&self, t: &Type) -> Size {
        let flat = |cells, bytes| Size {
            cells,
            bytes,
            depth: 0,
        };
        let bad = Size {
            cells: u64::MAX,
            bytes: u64::MAX,
            depth: u32::MAX,
        };
        match t {
            Type::Bool | Type::Enum(_) => flat(1, 1),
            Type::Int | Type::Time | Type::Amount(_) | Type::Coin(_) => flat(1, 8),
            Type::Wide => flat(1, 16),
            Type::Key | Type::Hash => flat(1, 32),
            Type::Bytes(n) => flat(1 + u64::from(*n).div_ceil(32), 4 + u64::from(*n)),
            Type::Right(_) => flat(1, 0),
            Type::Owed(_) => flat(4, 0),
            Type::List(t, n) => {
                let m = self.measure(t);
                let n = u64::from(*n);
                if n == 0 {
                    return bad;
                }
                Size {
                    cells: m.cells.saturating_mul(n).saturating_add(1),
                    bytes: m.bytes.saturating_mul(n).saturating_add(4),
                    depth: m.depth.saturating_add(1),
                }
            }
            Type::Struct(i) => self.0.get(usize::from(*i)).copied().unwrap_or(bad),
        }
    }
    pub fn cells(&self, t: &Type) -> u64 {
        self.measure(t).cells
    }
}
