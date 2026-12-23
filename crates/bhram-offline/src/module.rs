//! The part of offline cash the ledger runs.
//!
//! Money it holds: free bond of offline accounts, bonds of live lots,
//! values of live notes, and slashed money waiting for harmed receivers.
//! [`held`] adds these up again from the records.
//!
//! Life of a note issued at time 0 (owner's numbers, see `params`):
//! with a chip, until 6 h it can be paid to one phone; until 78 h it can be claimed; an
//! undisputed claim is paid 6 h after it was made; at 84 h the bond is
//! free. Without a chip the first number is 30 minutes and the others
//! follow. A proven copy at any time until then cuts the bond at once:
//! the penalty goes to insurance and fire immediately, the rest waits for
//! harmed receivers until nobody can claim the note any more, and at
//! least 6 h. So whoever kept to the claim time is counted before anybody
//! is paid, and coming online first gains nothing. Each gets the same,
//! by [`Params::share`]; what is left goes to insurance and fire as well.
//!
//! Notes that stand in for an online payment. A hop can say "only if that
//! payment does not come true" ([`Promise`]). It is shown and claimed in
//! the usual time. When it would be paid, the vote is asked. The payment
//! came true: the claim is void, and an undisputed note goes back to the
//! issuer. It can never come true: the claim is paid like any other.
//! Undecided: the money of this claim and the bond stay, however long that
//! takes, and the vote is asked again every hour. No clock decides here: a
//! payment that some members echoed is held for a week or longer, and the
//! note is over after hours. Other claims on the same note do not wait.
//! The records forget old payments, and one that came true long ago must
//! never look dead. A claim that names such a payment is not taken; if one
//! that was taken gets there, it ends, and value and bond are lost
//! (docs/OFFLINE.md says why no honest person can lose them).
//!
//! Under the emergency lock. Signatures may be forged then, but a hop
//! also shows a rung of the issuer's ladder, a secret that only he and
//! whoever he paid know. So a note can still be shown until its claim time
//! is over, by anybody, without a signature or a fee, and its receiver is
//! paid. The value goes back to the issuer only if nobody shows it in
//! that time, exactly as without the lock. Two receivers of one note are
//! no proof of a copy any more, and also no reason to give the issuer his
//! money back: a claim from before the lock is paid, the rest and the
//! bond stay where they are (`LotState::doubt`) for the release that ends
//! the lock to decide.
//!
//! Recovered wallets. When a recovery takes effect, the new wallet holds
//! every right over the old one's offline account: only it can take
//! deposit out, name phones and lock new bonds. What is already out keeps
//! its full worth. A note was locked with its value and its bond while
//! the old keys were good, for the signature of one phone, and the
//! receiver has no way to know about the recovery. If it lost its worth,
//! any cheat could pay offline and take the money back by recovering his
//! own wallet. The exposure is small: such a note is at most 6 h old. A
//! note nobody claims, and every bond, returns to the old account, which
//! is the new wallet's. A copy made with the old phone flags the old name
//! and the phone, not the new wallet: it may be a thief's work, and the
//! flagged account can never lock a bond again, whoever holds it.

use crate::attest::{Attestor, Evidence, Subject};
use crate::chain::{verify_chain, Chain};
use crate::error::{ensure, Error, Result};
use crate::params::*;
use crate::proof::{CopyProof, Offence};
use crate::types::*;
use bhram_core::encoding::{put_list, put_option, Decode, Encode, Reader};
use bhram_core::hash::tagged_hash;
use bhram_core::{Amount, CoreError, GenesisHash, Hash32, OwnerCommit};

/// Raise with every change of behaviour.
pub const VERSION: u16 = 4;
pub const DEPOSIT: u8 = 40;
pub const DEVICE: u8 = 41;
pub const ISSUE: u8 = 42;
pub const REDEEM: u8 = 43;
pub const COPY_PROOF: u8 = 44;
pub const WITHDRAW: u8 = 45;
pub const KINDS: [u8; 6] = [DEPOSIT, DEVICE, ISSUE, REDEEM, COPY_PROOF, WITHDRAW];

/// What the ledger offers. `pay`, `burn` and `to_insurance` take from
/// this module's bucket.
pub trait Host {
    fn height(&self) -> u64;
    fn time_ms(&self) -> u64;
    fn epoch(&self) -> u64;
    fn genesis(&self) -> GenesisHash;
    /// This very key signed; an heir's signature does not count here.
    fn signed_by(&self, who: &OwnerCommit) -> bool;
    fn get(&self, key: &Hash32) -> Option<Vec<u8>>;
    fn put(&mut self, key: Hash32, value: Vec<u8>) -> Result<()>;
    fn delete(&mut self, key: &Hash32);
    fn pay(&mut self, to: OwnerCommit, amount: Amount) -> Result<()>;
    fn burn(&mut self, amount: Amount) -> Result<()>;
    fn to_insurance(&mut self, amount: Amount) -> Result<()>;
    fn insurance(&self) -> u64;
    /// Who holds the rights of `who` now: `who`, or the wallet that a
    /// recovery put in its place, followed to the end.
    fn heir(&self, who: &OwnerCommit) -> OwnerCommit;
    /// Does the emergency lock hold (docs/KEYS.md)?
    fn locked(&self) -> bool;
    /// What became of this payment. `None` if this network does not decide
    /// payments by votes.
    fn fate(&self, p: &Promise) -> Option<Fate>;
}
/// Did the person who holds the rights of this wallet sign?
fn agrees(h: &impl Host, wallet: &OwnerCommit) -> bool {
    h.signed_by(&h.heir(wallet))
}

/// Transaction bodies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    /// Put money into the offline account of `owner`, who signs. The
    /// first deposit opens it and starts the seven days.
    Deposit { owner: OwnerCommit, amount: Amount },
    /// Name a phone of this wallet. Both sign. A phone belongs to one
    /// wallet for ever. New evidence replaces the old.
    Device {
        owner: OwnerCommit,
        device: OwnerCommit,
        evidence: Option<Evidence>,
    },
    /// Lock a bond out of the free deposit: for a note, whose value comes
    /// from the inputs, or for passing on a note later. `owner` signs.
    Issue {
        owner: OwnerCommit,
        device: OwnerCommit,
        kind: LotKind,
        value: Amount,
        ladder: Hash32,
    },
    /// Show the chain where a note went. With `claim`, the holder says he
    /// has not passed it on, and is paid after the settlement time.
    /// Without, anybody may do it for the holder, who is then paid at the
    /// end of the claim time unless a longer history turns up.
    Redeem {
        note: Hash32,
        hops: Vec<SignedHop>,
        claim: Option<Box<SignedHop>>,
    },
    /// Needs no signature and no fee; everything in it proves itself.
    /// `history` is the way of the note from its issuer to the copier,
    /// empty if that is the issuer. Without it, anybody with a phone key
    /// could sign two hops about a stranger's note and freeze it.
    CopyProof {
        proof: Box<CopyProof>,
        history: Vec<SignedHop>,
    },
    /// Take out free deposit. `owner` signs. Under the emergency lock no
    /// signature counts and anybody may send this, unsigned, but only for
    /// all of it, and only to the owner's own address, less the smallest
    /// fee. There the owner's backup key spends it.
    Withdraw { owner: OwnerCommit, amount: Amount },
}
impl Call {
    pub fn kind(&self) -> u8 {
        match self {
            Self::Deposit { .. } => DEPOSIT,
            Self::Device { .. } => DEVICE,
            Self::Issue { .. } => ISSUE,
            Self::Redeem { .. } => REDEEM,
            Self::CopyProof { .. } => COPY_PROOF,
            Self::Withdraw { .. } => WITHDRAW,
        }
    }
    pub fn body(&self) -> Vec<u8> {
        let mut o = Vec::new();
        match self {
            Self::Deposit { owner, amount } | Self::Withdraw { owner, amount } => {
                owner.encode(&mut o);
                amount.encode(&mut o);
            }
            Self::Device {
                owner,
                device,
                evidence,
            } => {
                owner.encode(&mut o);
                device.encode(&mut o);
                put_option(&mut o, evidence);
            }
            Self::Issue {
                owner,
                device,
                kind,
                value,
                ladder,
            } => {
                owner.encode(&mut o);
                device.encode(&mut o);
                kind.encode(&mut o);
                value.encode(&mut o);
                ladder.encode(&mut o);
            }
            Self::Redeem { note, hops, claim } => {
                note.encode(&mut o);
                put_list(&mut o, hops);
                match claim {
                    None => o.push(0),
                    Some(c) => {
                        o.push(1);
                        c.encode(&mut o);
                    }
                }
            }
            Self::CopyProof { proof, history } => {
                proof.encode(&mut o);
                put_list(&mut o, history);
            }
        }
        o
    }
    pub fn parse(kind: u8, body: &[u8]) -> Result<Self> {
        if body.len() > bhram_core::params::MAX_TX_BYTES {
            return Err(CoreError::TooLarge("offline body").into());
        }
        let r = &mut Reader::new(body);
        let call = match kind {
            DEPOSIT => Self::Deposit {
                owner: Decode::decode(r)?,
                amount: Decode::decode(r)?,
            },
            WITHDRAW => Self::Withdraw {
                owner: Decode::decode(r)?,
                amount: Decode::decode(r)?,
            },
            DEVICE => Self::Device {
                owner: Decode::decode(r)?,
                device: Decode::decode(r)?,
                evidence: r.option()?,
            },
            ISSUE => Self::Issue {
                owner: Decode::decode(r)?,
                device: Decode::decode(r)?,
                kind: Decode::decode(r)?,
                value: Decode::decode(r)?,
                ladder: Decode::decode(r)?,
            },
            REDEEM => Self::Redeem {
                note: Decode::decode(r)?,
                hops: r.list(MAX_HOPS, "hops")?,
                claim: r.option::<SignedHop>()?.map(Box::new),
            },
            COPY_PROOF => Self::CopyProof {
                proof: Box::new(Decode::decode(r)?),
                history: r.list(MAX_HOPS, "hops")?,
            },
            k => return Err(CoreError::UnknownTxKind(k).into()),
        };
        if r.remaining() != 0 {
            return Err(CoreError::TrailingBytes.into());
        }
        Ok(call)
    }
    /// Money in, money out, and verification work in milliseconds.
    pub fn quote(&self) -> (Amount, Amount, u32) {
        let zero = Amount::ZERO;
        match self {
            Self::Deposit { amount, .. } => (*amount, zero, 0),
            Self::Withdraw { amount, .. } => (zero, *amount, 0),
            Self::Issue {
                kind: LotKind::Note,
                value,
                ..
            } => (*value, zero, 0),
            Self::Issue { .. } => (zero, zero, 0),
            Self::Device { evidence, .. } => (zero, zero, if evidence.is_some() { 5 } else { 0 }),
            Self::Redeem { hops, claim, .. } => {
                let n = hops.len() + usize::from(claim.is_some());
                (zero, zero, n as u32)
            }
            Self::CopyProof { history, .. } => (zero, zero, 2 + history.len() as u32),
        }
    }
}

// --- records ---

/// Offline account of a wallet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Account {
    pub opened_ms: u64,
    /// Deposit that backs nothing at the moment. New notes are limited by
    /// this, and so is the total a wallet can have offline.
    pub free: Amount,
    /// Lots made so far; their numbers for [`lot_id`] are 1 to this.
    pub issued: u64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub owner: OwnerCommit,
    pub chip: Option<ChipKey>,
    pub attested_ms: u64,
}
/// What changes about a lot. The lot itself never does, so it can be
/// proven to offline phones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LotState {
    pub bond: Amount,
    /// Value not paid out yet.
    pub value: Amount,
    /// Slashed money for harmed receivers.
    pub pool: Amount,
    pub contested: bool,
    /// The harmed were paid; nothing more comes.
    pub closed: bool,
    /// Payout time, 0 for none.
    pub settle_ms: u64,
    /// Claims ever recorded, and those still to be paid.
    pub leaves: u32,
    pub live: u32,
    /// How often one whole note has left: paid to a receiver, or back to
    /// the issuer. Counts as claims in [`Params::share`].
    pub paid: u32,
    /// Of `live`, those shown under the emergency lock only.
    pub late: u32,
    /// Two receivers were shown under the lock. Nothing goes back.
    pub doubt: bool,
    hops: u32,
    /// Share of the claims that wait for a payment, once the others of a
    /// copied note were paid.
    kept: Option<Amount>,
    /// While paying: share of each and next claim to look at.
    paying: Option<Paying>,
    /// While cleaning up: next record to delete.
    cleaned: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Paying {
    share: Amount,
    next: u32,
    /// Claims so far whose payment is not decided; whether one was void;
    /// whether nobody will ever know about one.
    waiting: u32,
    void: bool,
    gone: bool,
}
/// The first hop shown of one giver at one place of the history. Encoded
/// with the lot first: `to` is any 32 bytes the giver likes, and must not
/// stand where [`Tagged`] has its mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    lot: Option<Hash32>,
    to: OwnerCommit,
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Leaf {
    /// First, for the same reason as in [`Seen`].
    index: u8,
    holder: OwnerCommit,
    payout: OwnerCommit,
    /// Holder claimed it himself.
    claimed: bool,
    live: bool,
    paid: bool,
    /// Shown under the emergency lock.
    late: bool,
    /// Good only if this payment does not come true.
    instead: Option<Promise>,
}

macro_rules! record {
    ($t:ident { $($f:ident),* }) => {
        impl Encode for $t {
            fn encode(&self, o: &mut Vec<u8>) { $(field_out(&self.$f, o);)* }
        }
        impl Decode for $t {
            const MAX_BYTES: usize = 4 * 1024;
            fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
                Ok(Self { $($f: field_in(r)?),* })
            }
        }
    };
}
trait Field: Sized {
    fn out(&self, o: &mut Vec<u8>);
    fn inn(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError>;
}
fn field_out<F: Field>(f: &F, o: &mut Vec<u8>) {
    f.out(o)
}
fn field_in<F: Field>(r: &mut Reader<'_>) -> std::result::Result<F, CoreError> {
    F::inn(r)
}
macro_rules! plain_field {
    ($($t:ty),*) => {$(impl Field for $t {
        fn out(&self, o: &mut Vec<u8>) { self.encode(o) }
        fn inn(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> { Decode::decode(r) }
    })*};
}
plain_field!(u8, u32, u64, Amount, OwnerCommit, Hash32, Paying, ChipKey);
impl Field for bool {
    fn out(&self, o: &mut Vec<u8>) {
        o.push(u8::from(*self))
    }
    fn inn(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        r.bool()
    }
}
impl<T: Encode + Decode> Field for Option<T> {
    fn out(&self, o: &mut Vec<u8>) {
        put_option(o, self)
    }
    fn inn(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        r.option()
    }
}
record!(Account {
    opened_ms,
    free,
    issued
});
record!(Device {
    owner,
    chip,
    attested_ms
});
record!(LotState {
    bond,
    value,
    pool,
    contested,
    closed,
    settle_ms,
    leaves,
    live,
    paid,
    late,
    doubt,
    hops,
    kept,
    paying,
    cleaned
});
record!(Paying {
    share,
    next,
    waiting,
    void,
    gone
});
record!(Seen { lot, to });
record!(Leaf {
    index,
    holder,
    payout,
    claimed,
    live,
    paid,
    late,
    instead
});

fn key(what: &str, parts: &[&[u8]]) -> Hash32 {
    Hash32(tagged_hash(&["offline/key/", what].concat(), parts))
}
pub fn account_key(owner: &OwnerCommit) -> Hash32 {
    key("account", &[&owner.0])
}
pub fn device_key(d: &OwnerCommit) -> Hash32 {
    key("device", &[&d.0])
}
/// Present exactly if this wallet or phone is flagged. Offline phones
/// fetch and prove these during a sync.
pub fn flag_key(who: &OwnerCommit) -> Hash32 {
    key("flag", &[&who.0])
}
/// Where the ledger keeps the bytes of a [`Lot`]; prove this record.
pub fn lot_key(lot: &Hash32) -> Hash32 {
    key("lot", &[&lot.0])
}
/// Id of the `number`-th lot of a wallet, counted from 1.
pub fn lot_id(owner: &OwnerCommit, number: u64) -> Hash32 {
    key("lot-id", &[&owner.0, &number.to_le_bytes()])
}
/// Every phone this call could get flagged, for nodes that keep an index
/// of flags. Whether it did, [`is_flagged`] tells afterwards.
pub fn may_flag(call: &Call) -> Vec<OwnerCommit> {
    let mut out: Vec<OwnerCommit> = match call {
        Call::Redeem { hops, claim, .. } => hops
            .iter()
            .chain(claim.as_deref())
            .map(SignedHop::signer)
            .collect(),
        Call::CopyProof { proof, .. } => vec![proof.offence().device],
        _ => Vec::new(),
    };
    out.sort();
    out.dedup();
    out
}
/// Where the ledger keeps the [`LotState`] of a lot.
pub fn state_key(lot: &Hash32) -> Hash32 {
    key("state", &[&lot.0])
}
/// Claim number `n` of a note.
fn leaf_key(note: &Hash32, n: u32) -> Hash32 {
    key("leaf", &[&note.0, &n.to_le_bytes()])
}
/// From holder and index to the number of the claim.
fn leaf_index(note: &Hash32, holder: &OwnerCommit, index: u8) -> Hash32 {
    key("leaf-of", &[&note.0, &holder.0, &[index]])
}
/// [`Seen`] of a giver at an index.
fn hop_key(note: &Hash32, giver: &OwnerCommit, index: u8) -> Hash32 {
    key("hop", &[&note.0, &giver.0, &[index]])
}
fn hop_number(note: &Hash32, n: u32) -> Hash32 {
    key("hop-number", &[&note.0, &n.to_le_bytes()])
}
fn due_key(minute: u64) -> Hash32 {
    key("due", &[&minute.to_le_bytes()])
}
fn due_next(minute: u64, lot: &Hash32) -> Hash32 {
    key("due-next", &[&minute.to_le_bytes(), &lot.0])
}
fn cursor_key() -> Hash32 {
    key("cursor", &[])
}
/// Records that carry money are listed under one key each, tagged, so
/// `held` can find them among all others.
fn read<T: Decode>(h: &impl Host, k: &Hash32) -> Result<Option<T>> {
    h.get(k)
        .map(|b| T::from_bytes(&b).map_err(Error::from))
        .transpose()
}
fn write<T: Encode>(h: &mut impl Host, k: Hash32, v: &T) -> Result<()> {
    h.put(k, v.to_bytes())
}

/// Reading for wallets, nodes and tests.
pub fn account(h: &impl Host, owner: &OwnerCommit) -> Result<Option<Account>> {
    Ok(read::<Tagged<Account>>(h, &account_key(owner))?.map(|t| t.0))
}
pub fn device(h: &impl Host, d: &OwnerCommit) -> Result<Option<Device>> {
    read(h, &device_key(d))
}
pub fn lot(h: &impl Host, id: &Hash32) -> Result<Option<Lot>> {
    read(h, &lot_key(id))
}
pub fn lot_state(h: &impl Host, id: &Hash32) -> Result<Option<LotState>> {
    Ok(read::<Tagged<LotState>>(h, &state_key(id))?.map(|t| t.0))
}
pub fn is_flagged(h: &impl Host, who: &OwnerCommit) -> bool {
    h.get(&flag_key(who)).is_some()
}

/// A record with a leading mark that no other record starts with. Others
/// may not begin with bytes a user can choose: [`held`] would count them,
/// disagree with the bucket and stop the ledger.
struct Tagged<T>(T);
trait Mark {
    const MARK: [u8; 8];
    fn money(&self) -> [Amount; 3];
}
impl Mark for Account {
    const MARK: [u8; 8] = *b"OFLACCT1";
    fn money(&self) -> [Amount; 3] {
        [self.free, Amount::ZERO, Amount::ZERO]
    }
}
impl Mark for LotState {
    const MARK: [u8; 8] = *b"OFLSTAT1";
    fn money(&self) -> [Amount; 3] {
        [self.bond, self.value, self.pool]
    }
}
impl<T: Mark + Encode> Encode for Tagged<T> {
    fn encode(&self, o: &mut Vec<u8>) {
        o.extend_from_slice(&T::MARK);
        self.0.encode(o);
    }
}
impl<T: Mark + Decode> Decode for Tagged<T> {
    const MAX_BYTES: usize = 8 + 512;
    fn decode(r: &mut Reader<'_>) -> std::result::Result<Self, CoreError> {
        if r.array::<8>()? != T::MARK {
            return Err(CoreError::Invalid("offline record"));
        }
        T::decode(r).map(Self)
    }
}

/// Decode records as a node's proof shows them, without a ledger.
/// [`Lot`] and its key need no helper: `Lot::from_bytes`.
pub fn account_from(bytes: &[u8]) -> Result<Account> {
    Ok(Tagged::from_bytes(bytes)?.0)
}
pub fn state_from(bytes: &[u8]) -> Result<LotState> {
    Ok(Tagged::from_bytes(bytes)?.0)
}
pub fn device_from(bytes: &[u8]) -> Result<Device> {
    Ok(Device::from_bytes(bytes)?)
}

/// All money according to the records. Must equal the bucket.
pub fn held<'a>(records: impl Iterator<Item = &'a [u8]>) -> Result<u128> {
    fn sum<T: Mark + Decode>(b: &[u8]) -> Result<u128> {
        let t = Tagged::<T>::from_bytes(b)?;
        Ok(t.0.money().iter().map(|a| u128::from(a.micro())).sum())
    }
    let mut total = 0u128;
    for b in records {
        if b.starts_with(&Account::MARK) {
            total += sum::<Account>(b)?;
        } else if b.starts_with(&LotState::MARK) {
            total += sum::<LotState>(b)?;
        }
    }
    Ok(total)
}

// --- the rules ---

pub struct Offline {
    pub params: Params,
    pub attestor: Box<dyn Attestor>,
    /// Encoded [`crate::attest::ChipSettings`], empty if off.
    pub settings: Vec<u8>,
}
impl Default for Offline {
    /// Owner's numbers, chip tier off.
    fn default() -> Self {
        Self::new(crate::attest::ChipSettings::default())
    }
}
impl Offline {
    /// Owner's numbers with the chip settings of the genesis file.
    pub fn new(chips: crate::attest::ChipSettings) -> Self {
        let off = chips == crate::attest::ChipSettings::default();
        Self {
            params: Params::V1,
            settings: if off { Vec::new() } else { chips.to_bytes() },
            attestor: Box::new(chips),
        }
    }
}

const GONE: Error = Error::Rule("no such note, or its time is over");

impl Offline {
    /// Check everything first, then change; an error may still come from
    /// the ledger, which then drops all changes of the transaction.
    pub fn apply(&self, h: &mut impl Host, call: &Call) -> Result<()> {
        match call {
            Call::Deposit { owner, amount } => self.deposit(h, owner, *amount),
            Call::Withdraw { owner, amount } => self.withdraw(h, owner, *amount),
            Call::Device {
                owner,
                device,
                evidence,
            } => self.device(h, owner, device, evidence.as_ref()),
            Call::Issue {
                owner,
                device,
                kind,
                value,
                ladder,
            } => self.issue(h, owner, device, *kind, *value, ladder),
            Call::Redeem { note, hops, claim } => self.redeem(h, note, hops, claim.as_deref()),
            Call::CopyProof { proof, history } => self.copy_proof(h, proof, history),
        }
    }

    fn deposit(&self, h: &mut impl Host, owner: &OwnerCommit, amount: Amount) -> Result<()> {
        ensure(!amount.is_zero(), "nothing to deposit")?;
        ensure(agrees(h, owner), "the owner did not sign")?;
        ensure(!is_flagged(h, owner), "this wallet is flagged for good")?;
        let mut a = account(h, owner)?.unwrap_or(Account {
            opened_ms: h.time_ms(),
            free: Amount::ZERO,
            issued: 0,
        });
        a.free = a.free.checked_add(amount)?;
        write(h, account_key(owner), &Tagged(a))
    }
    fn withdraw(&self, h: &mut impl Host, owner: &OwnerCommit, amount: Amount) -> Result<()> {
        ensure(!amount.is_zero(), "nothing to withdraw")?;
        ensure(h.locked() || agrees(h, owner), "the owner did not sign")?;
        let mut a = account(h, owner)?.ok_or(Error::Rule("no offline account"))?;
        ensure(
            !h.locked() || amount == a.free,
            "under the lock a deposit goes home whole",
        )?;
        a.free = a.free.checked_sub(amount)?;
        write(h, account_key(owner), &Tagged(a))
    }

    fn device(
        &self,
        h: &mut impl Host,
        owner: &OwnerCommit,
        id: &OwnerCommit,
        evidence: Option<&Evidence>,
    ) -> Result<()> {
        // The phone signs hops with this very key, so nobody else can
        // speak for it.
        ensure(
            agrees(h, owner) && h.signed_by(id) && h.heir(id) == *id,
            "wallet and phone must both sign",
        )?;
        ensure(
            !is_flagged(h, owner) && !is_flagged(h, id),
            "this wallet is flagged for good",
        )?;
        ensure(account(h, owner)?.is_some(), "no offline account")?;
        let old = device(h, id)?;
        ensure(
            old.as_ref().is_none_or(|d| d.owner == *owner),
            "this phone belongs to another wallet",
        )?;
        let chip = match evidence {
            None => None,
            Some(e) => {
                let about = Subject {
                    genesis: h.genesis(),
                    owner: *owner,
                    device: *id,
                    epoch: h.epoch(),
                    now_ms: h.time_ms(),
                };
                Some(self.attestor.check(&about, e)?)
            }
        };
        // Notes in the field were signed with the chip the phone had, so
        // it can be renewed but never exchanged or dropped.
        ensure(
            old.is_none_or(|d| d.chip == chip),
            "a phone keeps the chip key it was registered with",
        )?;
        let d = Device {
            owner: *owner,
            chip,
            attested_ms: h.time_ms(),
        };
        write(h, device_key(id), &d)
    }

    fn issue(
        &self,
        h: &mut impl Host,
        owner: &OwnerCommit,
        id: &OwnerCommit,
        kind: LotKind,
        value: Amount,
        ladder: &Hash32,
    ) -> Result<()> {
        let now = h.time_ms();
        ensure(agrees(h, owner), "the owner did not sign")?;
        ensure(
            !is_flagged(h, owner) && !is_flagged(h, id),
            "this wallet is flagged for good",
        )?;
        let mut a = account(h, owner)?.ok_or(Error::Rule("no offline account"))?;
        ensure(
            now.saturating_sub(a.opened_ms) >= self.params.wallet_age_ms,
            "a new wallet waits 7 days before it can pay offline",
        )?;
        let d = device(h, id)?.ok_or(Error::Rule("this phone is not registered"))?;
        ensure(d.owner == *owner, "this phone belongs to another wallet")?;
        let fresh = now.saturating_sub(d.attested_ms) <= self.params.attest_ms;
        let tier = if d.chip.is_some() && fresh {
            Tier::Chip
        } else {
            Tier::Plain
        };
        ensure(
            kind == LotKind::Note || self.params.max_hops > 1,
            "a note changes hands once, then somebody goes online",
        )?;
        let t = self.params.tier(tier);
        ensure(
            (self.params.min_note..=t.limit).contains(&value.micro()),
            "the amount is outside the limit for this phone",
        )?;
        let bond = value.mul_div(t.bond_ratio, 1)?;
        a.free = a
            .free
            .checked_sub(bond)
            .map_err(|_| Error::Rule("not enough free deposit for the bond"))?;
        a.issued = a
            .issued
            .checked_add(1)
            .ok_or(Error::Rule("too many notes"))?;
        let lot = Lot {
            id: lot_id(owner, a.issued),
            kind,
            tier,
            owner: *owner,
            device: *id,
            chip: d.chip,
            value,
            bond,
            issued_ms: now,
            beacon: Hash32(tagged_hash(
                "offline/beacon",
                &[
                    &h.genesis().0,
                    &h.height().to_le_bytes(),
                    &now.to_le_bytes(),
                ],
            )),
            ladder: *ladder,
        };
        let note = kind == LotKind::Note;
        let state = LotState {
            bond,
            value: if note { value } else { Amount::ZERO },
            ..LotState::default()
        };
        write(h, account_key(owner), &Tagged(a))?;
        write(h, lot_key(&lot.id), &lot)?;
        write(h, state_key(&lot.id), &Tagged(state))?;
        if note {
            schedule(h, self.params.deadline(tier, now), &lot.id)?;
        }
        schedule(h, self.params.release(tier, now, !note), &lot.id)
    }

    fn redeem(
        &self,
        h: &mut impl Host,
        id: &Hash32,
        hops: &[SignedHop],
        claim: Option<&SignedHop>,
    ) -> Result<()> {
        let now = h.time_ms();
        let genesis = h.genesis();
        let note = lot(h, id)?.ok_or(GONE)?;
        let mut state = lot_state(h, id)?.ok_or(GONE)?;
        ensure(state.paying.is_none(), "the note is being paid out")?;
        ensure(!state.closed, "this note is closed")?;
        ensure(
            state.contested || now < self.params.deadline(note.tier, note.issued_ms),
            "the time to claim this note is over",
        )?;
        ensure(!hops.is_empty() || claim.is_some(), "nothing to show")?;
        let late = h.locked();
        ensure(
            !late || claim.is_none(),
            "under the lock a note is shown, not claimed: no signature of the receiver counts",
        )?;

        // 1. The history is valid.
        let chain = self.history(h, &note, hops)?;
        let instead = hops.last().and_then(|s| s.hop.to.instead());
        ensure(
            instead.is_none_or(|p| {
                let fate = h.fate(p);
                matches!(fate, Some(Fate::Waits | Fate::Final | Fate::Dead))
            }),
            "this network cannot tell what became of that payment",
        )?;
        let mut payout = chain.holder;
        if late {
            // A phone key opens nothing under the lock, the backup key of
            // its wallet does.
            if let Some(d) = device(h, &chain.holder)? {
                payout = h.heir(&d.owner);
            }
        }
        if let Some(c) = claim {
            let Target::Redeem { payout: to } = &c.hop.to else {
                return Err(Error::Rule("the claim is not a claim"));
            };
            ensure(
                c.hop.note == *id
                    && c.hop.index == chain.next
                    && c.hop.prev == chain.tip
                    && c.signer() == chain.holder,
                "the claim does not fit the history",
            )?;
            let chip = device(h, &chain.holder)?.and_then(|d| d.chip);
            c.verify(&genesis, chip.as_ref())?;
            ensure(!to.is_zero(), "the claim pays nobody")?;
            payout = *to;
        }

        // 2. Compare every signature with what is known. Same giver, same
        // place, other receiver: a copy.
        let mut news = false;
        let mut copies = Vec::new();
        for s in hops.iter().chain(claim) {
            let (giver, index) = (s.signer(), s.hop.index);
            let here = Seen {
                to: s.hop.to.receiver(),
                lot: s.hop.to.lot(),
            };
            let k = hop_key(id, &giver, index);
            match read::<Seen>(h, &k)? {
                Some(old) if old.to == here.to => {}
                Some(old) => copies.push((giver, index, [old.lot, here.lot])),
                None => {
                    ensure(state.hops < MAX_LEAVES * 5, "too many claims on one note")?;
                    write(h, k, &here)?;
                    write(h, hop_number(id, state.hops), &k)?;
                    state.hops += 1;
                    news = true;
                    // He passed it on, so a claim shown for him before
                    // was only out of date.
                    if let Some(n) = read::<u32>(h, &leaf_index(id, &giver, index))? {
                        if !matches!(s.hop.to, Target::Redeem { .. }) {
                            self.kill(h, &mut state, id, n)?;
                        }
                    }
                }
            }
        }

        // 3. The new holder.
        let k = leaf_index(id, &chain.holder, chain.next);
        let passed_on = read::<Seen>(h, &hop_key(id, &chain.holder, chain.next))?
            .is_some_and(|s| s.to != Target::Redeem { payout }.receiver());
        match read::<u32>(h, &k)? {
            Some(n) => {
                let mut l: Leaf = read(h, &leaf_key(id, n))?.ok_or(GONE)?;
                if !late && l.instead.is_some() && l.instead.as_ref() != instead {
                    // The giver signed two conditions, which convicts him
                    // below. His receiver does not suffer from it.
                    l.instead = None;
                    if !l.live && !l.paid {
                        l.live = true;
                        state.live += 1;
                    }
                    write(h, leaf_key(id, n), &l)?;
                    news = true;
                }
                if claim.is_some() && !l.claimed && l.live && !passed_on {
                    (l.claimed, l.payout) = (true, payout);
                    write(h, leaf_key(id, n), &l)?;
                    news = true;
                }
            }
            None if passed_on => {}
            None => {
                ensure(state.leaves < MAX_LEAVES, "too many claims on one note")?;
                let l = Leaf {
                    holder: chain.holder,
                    index: chain.next,
                    payout,
                    claimed: claim.is_some(),
                    live: true,
                    paid: false,
                    late,
                    instead: instead.cloned(),
                };
                write(h, leaf_key(id, state.leaves), &l)?;
                write(h, k, &state.leaves)?;
                state.leaves += 1;
                state.live += 1;
                state.late += u32::from(late);
                news = true;
            }
        }
        if late && !copies.is_empty() {
            // Not a sentence, which would need signatures that count.
            news |= !state.doubt && !state.contested;
            state.doubt |= !state.contested;
            copies.clear();
        }
        for (giver, index, lots) in copies {
            let lots: Vec<Hash32> = lots.into_iter().flatten().collect();
            let o = Offence {
                device: giver,
                note: *id,
                index,
            };
            news |= self.convict(h, &mut state, &o, &lots)?;
        }
        ensure(news, "nothing new")?;
        if !state.contested && !state.value.is_zero() {
            let at = if claim.is_some() {
                now.saturating_add(self.params.settle_ms)
            } else {
                self.params.deadline(note.tier, note.issued_ms)
            };
            if state.settle_ms == 0 || at < state.settle_ms {
                state.settle_ms = at;
                schedule(h, at, id)?;
            }
        }
        write(h, state_key(id), &Tagged(state))
    }

    fn history(&self, h: &impl Host, note: &Lot, hops: &[SignedHop]) -> Result<Chain> {
        let mut relays = Vec::new();
        for s in hops.iter().skip(1) {
            if let Target::Pay { lot: l, .. } = &s.hop.to {
                relays.push(lot(h, l)?.ok_or(Error::Rule("the relay lot is missing"))?);
            }
        }
        verify_chain(&self.params, &h.genesis(), note, hops, |l| {
            relays.iter().find(|r| r.id == *l)
        })
    }

    /// Takes a claim off the list, for example of a man who passed the
    /// note on.
    fn kill(&self, h: &mut impl Host, state: &mut LotState, id: &Hash32, n: u32) -> Result<()> {
        let k = leaf_key(id, n);
        if let Some(mut l) = read::<Leaf>(h, &k)? {
            if l.live {
                l.live = false;
                write(h, k, &l)?;
                state.live = state.live.saturating_sub(1);
                state.late = state.late.saturating_sub(u32::from(l.late));
            }
        }
        Ok(())
    }

    fn copy_proof(&self, h: &mut impl Host, p: &CopyProof, history: &[SignedHop]) -> Result<()> {
        let o = p.offence();
        let d = device(h, &o.device)?
            .ok_or(Error::Rule("this phone has no bond and nothing to lose"))?;
        // Cheap refusals before any signature is checked.
        let (Some(note), Some(mut state)) = (lot(h, &o.note)?, lot_state(h, &o.note)?) else {
            // The note is long settled and there is no bond left to cut,
            // but a copier is never forgiven.
            ensure(!is_flagged(h, &o.device), "this copy is known")?;
            p.verify(&h.genesis(), d.chip.as_ref())?;
            return self.flag(h, &d, &o).map(|_| ());
        };
        ensure(
            history.len() == usize::from(o.index),
            "the way of the note to the copier is missing",
        )?;
        let mut any = !is_flagged(h, &o.device) || (o.index == 0 && !state.bond.is_zero());
        for l in p.lots() {
            any |= lot_state(h, &l)?.is_some_and(|s| !s.bond.is_zero())
                && lot(h, &l)?.is_some_and(|x| x.device == o.device);
        }
        ensure(any, "this copy is known")?;
        let chain = self.history(h, &note, history)?;
        ensure(chain.holder == o.device, "the copier never held this note")?;
        p.verify(&h.genesis(), d.chip.as_ref())?;
        self.convict(h, &mut state, &o, &p.lots())?;
        write(h, state_key(&o.note), &Tagged(state))
    }

    fn flag(&self, h: &mut impl Host, d: &Device, o: &Offence) -> Result<bool> {
        let mut changed = false;
        for who in [d.owner, o.device] {
            if !is_flagged(h, &who) {
                // Nobody checked that this note ever was: see [`Seen`].
                h.put(flag_key(&who), [&[0], o.note.0.as_slice()].concat())?;
                changed = true;
            }
        }
        Ok(changed)
    }

    /// The proof stands: flag the wallet, cut the bond, open the note to
    /// the harmed. `state` is that of the note and is written by the
    /// caller. Returns whether anything changed.
    fn convict(
        &self,
        h: &mut impl Host,
        state: &mut LotState,
        o: &Offence,
        named: &[Hash32],
    ) -> Result<bool> {
        let mut changed = false;
        let Some(d) = device(h, &o.device)? else {
            // Only a registered phone can own a lot, so this one had
            // nothing at stake and gave nothing away.
            return Ok(false);
        };
        changed |= self.flag(h, &d, o)?;
        if let Some(n) = read::<u32>(h, &leaf_index(&o.note, &o.device, o.index))? {
            self.kill(h, state, &o.note, n)?;
        }
        // At index 0 the bond is the note's own, whatever the hop says.
        let mut lots = named.to_vec();
        if o.index == 0 {
            lots = vec![o.note];
        }
        for l in lots {
            let Some(the_lot) = lot(h, &l)?.filter(|x| x.device == o.device) else {
                continue;
            };
            let own = l == o.note;
            if own != (the_lot.kind == LotKind::Note) {
                continue;
            }
            let bond = if own {
                state.bond
            } else {
                lot_state(h, &l)?.map_or(Amount::ZERO, |s| s.bond)
            };
            if bond.is_zero() {
                continue;
            }
            let penalty = the_lot
                .value
                .mul_div(self.params.tier(the_lot.tier).penalty_ratio, 1)?
                .min(bond);
            let rest = bond.checked_sub(penalty)?;
            if own {
                state.bond = Amount::ZERO;
            } else {
                let mut s = lot_state(h, &l)?.ok_or(GONE)?;
                s.bond = Amount::ZERO;
                write(h, state_key(&l), &Tagged(s))?;
            }
            if !state.closed {
                self.sink(h, penalty)?;
                state.pool = state.pool.checked_add(rest)?;
            } else {
                self.sink(h, bond)?;
            }
            changed = true;
        }
        if !state.contested {
            state.contested = true;
            let note = lot(h, &o.note)?.ok_or(GONE)?;
            state.settle_ms = h
                .time_ms()
                .saturating_add(self.params.settle_ms)
                .max(self.params.deadline(note.tier, note.issued_ms));
            schedule(h, state.settle_ms, &o.note)?;
            changed = true;
        }
        Ok(changed)
    }

    /// Insurance up to its cap, the rest is burned.
    fn sink(&self, h: &mut impl Host, amount: Amount) -> Result<()> {
        let room = self.params.insurance_cap.saturating_sub(h.insurance());
        let safe = Amount::from_micro(amount.micro().min(room))?;
        if !safe.is_zero() {
            h.to_insurance(safe)?;
        }
        let rest = amount.checked_sub(safe)?;
        if !rest.is_zero() {
            h.burn(rest)?;
        }
        Ok(())
    }

    /// Once per block, before its transactions.
    pub fn on_block(&self, h: &mut impl Host) -> Result<()> {
        let now = h.time_ms() / SLOT_MS;
        let Some(mut minute) = read::<u64>(h, &cursor_key())? else {
            return Ok(());
        };
        let start = minute;
        let (mut steps, mut looks) = (MAX_STEPS_PER_BLOCK, 4_096u32);
        while minute <= now && steps > 0 && looks > 0 {
            let Some(id) = read::<Hash32>(h, &due_key(minute))? else {
                minute += 1;
                looks -= 1;
                continue;
            };
            // Unlink first: the work may schedule something new.
            let next = due_next(minute, &id);
            let after = h.get(&next);
            h.delete(&next);
            match after {
                Some(b) if !b.is_empty() => h.put(due_key(minute), b)?,
                _ => h.delete(&due_key(minute)),
            }
            let done = self.due(h, &id, &mut steps)?;
            if !done {
                link(h, minute, &id)?;
            }
        }
        if minute != start {
            write(h, cursor_key(), &minute)?;
        }
        Ok(())
    }

    /// Everything that is due for one lot. False if it ran out of steps.
    fn due(&self, h: &mut impl Host, id: &Hash32, steps: &mut u32) -> Result<bool> {
        *steps = steps.saturating_sub(1);
        let now = h.time_ms();
        let (Some(l), Some(mut s)) = (lot(h, id)?, lot_state(h, id)?) else {
            return Ok(true);
        };
        if s.paying.is_none() && s.settle_ms != 0 && now >= s.settle_ms {
            let total = s.value.checked_add(s.pool)?;
            // Who was shown before the lock is sure. In doubt nobody else
            // is paid here.
            let live = s.live.saturating_sub(if s.doubt { s.late } else { 0 });
            let all = live.saturating_add(s.paid);
            let share = match live {
                0 => Amount::ZERO,
                _ if s.kept.is_some() => s.kept.unwrap_or(Amount::ZERO),
                n => total
                    .mul_div(1, u64::from(n))?
                    .min(Amount::from_micro(self.params.share(
                        l.tier,
                        l.value.micro(),
                        all,
                    ))?),
            };
            s.paying = Some(Paying {
                share,
                next: 0,
                waiting: 0,
                void: false,
                gone: false,
            });
        }
        if let Some(mut p) = s.paying {
            // An undisputed note has at most one claim per hop. It is paid
            // in one go, so nobody ever finds it half paid.
            while p.next < s.leaves && (*steps > 0 || !s.contested) {
                *steps = steps.saturating_sub(1);
                let k = leaf_key(id, p.next);
                p.next += 1;
                let mine = |x: &Leaf| x.live && !(s.doubt && x.late);
                let Some(mut leaf) = read::<Leaf>(h, &k)?.filter(mine) else {
                    continue;
                };
                match leaf.instead.as_ref().map(|x| h.fate(x)) {
                    Some(None | Some(Fate::Early | Fate::Waits)) => {
                        p.waiting = p.waiting.saturating_add(1);
                        continue;
                    }
                    Some(Some(Fate::Final)) => {
                        (leaf.live, p.void) = (false, true);
                        write(h, k, &leaf)?;
                        continue;
                    }
                    Some(Some(Fate::Gone)) => {
                        (leaf.live, p.gone) = (false, true);
                        write(h, k, &leaf)?;
                        continue;
                    }
                    Some(Some(Fate::Dead)) | None => {}
                }
                leaf.live = false;
                // A flagged wallet is never harmed. Its share is not
                // spread to the others: that would only move the
                // attacker's next claim to a clean name.
                let guilty = is_flagged(h, &leaf.holder)
                    || is_flagged(h, &leaf.payout)
                    || device(h, &leaf.holder)?.is_some_and(|d| is_flagged(h, &d.owner));
                if !guilty && !p.share.is_zero() {
                    let from_value = p.share.min(s.value);
                    s.value = s.value.checked_sub(from_value)?;
                    s.pool = s.pool.checked_sub(p.share.checked_sub(from_value)?)?;
                    h.pay(leaf.payout, p.share)?;
                    leaf.paid = true;
                    s.paid = s.paid.saturating_add(1);
                }
                write(h, k, &leaf)?;
            }
            s.paying = Some(p);
            if p.next < s.leaves {
                write(h, state_key(id), &Tagged(s))?;
                return Ok(false);
            }
            s.paying = None;
            s.closed = s.contested || s.doubt || p.gone;
            if p.gone && !s.doubt && !s.bond.is_zero() {
                let bond = std::mem::replace(&mut s.bond, Amount::ZERO);
                self.sink(h, bond)?;
            }
            let keep = p.share.mul_div(u64::from(p.waiting), 1)?;
            if p.waiting > 0 {
                s.live = p.waiting.saturating_add(if s.doubt { s.late } else { 0 });
                s.settle_ms = now.saturating_add(RELOOK_MS);
                s.kept = s.closed.then_some(p.share);
                schedule(h, s.settle_ms, id)?;
            } else {
                (s.settle_ms, s.live, s.late) = (0, 0, 0);
            }
            // The payment came true, so the note was never given. It goes
            // back at the end of the claim time, below.
            let unused = p.void && !s.contested && p.waiting == 0;
            if !s.doubt && !unused {
                let from_value = s.value.checked_add(s.pool)?.checked_sub(keep)?.min(s.value);
                let from_pool = s
                    .value
                    .checked_add(s.pool)?
                    .checked_sub(keep)?
                    .checked_sub(from_value)?;
                s.value = s.value.checked_sub(from_value)?;
                s.pool = s.pool.checked_sub(from_pool)?;
                let left = from_value.checked_add(from_pool)?;
                if !left.is_zero() {
                    self.sink(h, left)?;
                }
            }
        }
        if s.doubt && s.settle_ms == 0 {
            write(h, state_key(id), &Tagged(s))?;
            return Ok(true);
        }
        if s.settle_ms == 0
            && !s.value.is_zero()
            && now >= self.params.deadline(l.tier, l.issued_ms)
        {
            // Nobody ever showed it, or the payment it stood in for came
            // true: back to the issuer.
            self.credit(h, &l.owner, s.value)?;
            s.value = Amount::ZERO;
            s.paid = s.paid.saturating_add(1);
        }
        let release = self
            .params
            .release(l.tier, l.issued_ms, l.kind == LotKind::Relay);
        if now < release || s.settle_ms != 0 {
            if s.settle_ms == 0 && now >= self.params.deadline(l.tier, l.issued_ms) {
                // Paid late: the release event may have passed already.
                schedule(h, release, id)?;
            }
            write(h, state_key(id), &Tagged(s))?;
            return Ok(true);
        }
        if !s.bond.is_zero() {
            self.credit(h, &l.owner, s.bond)?;
            s.bond = Amount::ZERO;
        }
        // Clean up, a few records per block.
        let last = s.leaves.max(s.hops);
        while s.cleaned < last && *steps > 0 {
            *steps -= 1;
            let k = leaf_key(id, s.cleaned);
            if let Some(leaf) = read::<Leaf>(h, &k)? {
                h.delete(&leaf_index(id, &leaf.holder, leaf.index));
                h.delete(&k);
            }
            let k = hop_number(id, s.cleaned);
            if let Some(hop) = read::<Hash32>(h, &k)? {
                h.delete(&hop);
                h.delete(&k);
            }
            s.cleaned += 1;
        }
        if s.cleaned < last {
            write(h, state_key(id), &Tagged(s))?;
            return Ok(false);
        }
        h.delete(&lot_key(id));
        h.delete(&state_key(id));
        Ok(true)
    }
    fn credit(&self, h: &mut impl Host, owner: &OwnerCommit, amount: Amount) -> Result<()> {
        let mut a = account(h, owner)?.ok_or(Error::Rule("no offline account"))?;
        a.free = a.free.checked_add(amount)?;
        write(h, account_key(owner), &Tagged(a))
    }
}

/// Look at this lot in the first block at or after `at_ms`.
fn schedule(h: &mut impl Host, at_ms: u64, id: &Hash32) -> Result<()> {
    // Round up: never before its time.
    let mut minute = at_ms.div_ceil(SLOT_MS);
    match read::<u64>(h, &cursor_key())? {
        Some(c) => minute = minute.max(c),
        None => write(h, cursor_key(), &(h.time_ms() / SLOT_MS))?,
    }
    link(h, minute, id)
}
fn link(h: &mut impl Host, minute: u64, id: &Hash32) -> Result<()> {
    let next = due_next(minute, id);
    if h.get(&next).is_some() {
        return Ok(()); // already on this minute's list
    }
    let head = h.get(&due_key(minute)).unwrap_or_default();
    h.put(next, head)?;
    write(h, due_key(minute), id)
}
