//! One proof for many payments, and the rules around it.
//!
//! A [`Record`] says: "for each of these payments, in this order, there
//! is a valid pool proof for exactly these public values". Its one public
//! output is a BLAKE3 digest of the epoch, the position of the first
//! payment, their number, and every payment's id and public values. The
//! verifier computes that digest itself from the history it holds, so a
//! record fits one list of payments and no other.
//!
//! What a record is not: it does not say a payment was allowed. Whether a
//! nullifier was fresh, a root was known and the pool had the money is
//! checked when the history is replayed, as always. And that the id in
//! the list belongs to the public values is the caller's to check: the
//! id is part of the digest, not of what the pool proof proves.

use crate::inner::{self, PoolProof, RawProof, Shape};
use crate::system::{Key, Prover, Settings, SystemError, Verifier};
use crate::wires::{BuildError, Builder, Program, Values, Word, F};
use bhram_core::hash::tagged_hash;
use bhram_core::{CoreError, Decode, Encode, Reader};
use bhram_private::circuit::Statement;
use bhram_private::proof::Proof;
use p3_field::PrimeField32;

/// Which kind of argument a record carries. 1 is this one: a hash-based
/// STARK that verifies STARKs. A lattice folding scheme gets a new
/// number; records of both kinds can stand side by side in one history,
/// because a record speaks about payments, not about proofs.
pub const HASH_STARK: u16 = 1;
/// Raised with every change of circuit, settings, digest or pool proof.
pub const VERSION: u16 = 1;

/// One payment as the history keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payment {
    /// Transaction id.
    pub id: [u8; 32],
    /// Everything the pool proof is about.
    pub statement: Statement,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub system: u16,
    pub version: u16,
    pub epoch: u64,
    /// Position in the epoch of the first payment covered.
    pub first: u32,
    pub count: u32,
    pub proof: Vec<u8>,
}

/// Checked before anything is parsed.
pub const MAX_RECORD_PROOF: usize = 2 * 1024 * 1024;

impl Encode for Record {
    fn encode(&self, out: &mut Vec<u8>) {
        self.system.encode(out);
        self.version.encode(out);
        self.epoch.encode(out);
        self.first.encode(out);
        self.count.encode(out);
        bhram_core::encoding::put_bytes(out, &self.proof);
    }
}
impl Decode for Record {
    const MAX_BYTES: usize = 24 + MAX_RECORD_PROOF;
    fn decode(r: &mut Reader<'_>) -> Result<Self, CoreError> {
        Ok(Self {
            system: Decode::decode(r)?,
            version: Decode::decode(r)?,
            epoch: Decode::decode(r)?,
            first: Decode::decode(r)?,
            count: Decode::decode(r)?,
            proof: r.bytes(MAX_RECORD_PROOF, "record proof")?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldError {
    /// Another proof system, or another version of this one.
    UnknownSystem,
    /// No circuit for this many payments.
    Count,
    /// A payment with values no pool proof can speak about.
    Statement,
    /// The payments the record names are not the ones at hand.
    Coverage,
    /// The proof does not hold for these payments.
    BadProof,
    /// A raw pool proof given to the compactor is not valid.
    BadRawProof(usize),
    /// The circuit cannot follow this proof's transcript. By design, for
    /// fewer than one proof in 2^30; that one keeps its raw proof.
    Unlucky(usize),
    /// A mistake in this crate.
    Internal,
}

/// Settings of the compressed proof, see docs/FOLD.md for their strength.
/// Over 100 bits by the bound of 2020 up to 2^19 rows (one to four
/// payments): `system::security_2020`.
pub const SETTINGS: Settings = Settings {
    log_blowup: 2,
    queries: 96,
    query_grinding: 24,
    commit_grinding: 12,
    batch_grinding: 20,
    log_arity: 3,
    log_final: 5,
};

/// Start of the transcript: system, version, settings and size.
fn domain(settings: &Settings, size: usize) -> [u8; 32] {
    let settings = [
        settings.log_blowup,
        settings.queries,
        settings.query_grinding,
        settings.commit_grinding,
        settings.batch_grinding,
        size,
    ]
    .map(|v| (v as u64).to_le_bytes());
    tagged_hash(
        "fold-v1",
        &[&HASH_STARK.to_le_bytes(), &VERSION.to_le_bytes(), &settings.concat()],
    )
}

fn leaf_tag() -> [u32; 8] {
    inner::words_of(&tagged_hash("fold-payment", &[]))
}
fn list_tag() -> [u32; 8] {
    inner::words_of(&tagged_hash("fold-list", &[]))
}

/// The public values as the pool's transcript absorbs them.
fn statement_words(s: &Statement) -> Option<Vec<u32>> {
    Some(s.to_field()?.iter().map(|v: &F| v.to_unique_u32()).collect())
}

fn hash_words(words: &[u32]) -> [u32; 8] {
    let mut h = blake3::Hasher::new();
    for w in words {
        h.update(&w.to_le_bytes());
    }
    inner::words_of(h.finalize().as_bytes())
}

fn header(epoch: u64, first: u32, count: u32) -> [u32; 4] {
    [epoch as u32, (epoch >> 32) as u32, first, count]
}

/// The public output for a list of payments, in a circuit for `size`.
/// Free places repeat the last payment; the number of real ones is in
/// the digest.
pub fn digest(
    epoch: u64,
    first: u32,
    payments: &[Payment],
    size: usize,
) -> Result<[u32; 8], FoldError> {
    let count = u32::try_from(payments.len()).map_err(|_| FoldError::Count)?;
    let mut list = list_tag().to_vec();
    list.extend(header(epoch, first, count));
    let mut leaf = [0; 8];
    for i in 0..size {
        if let Some(p) = payments.get(i) {
            let mut words = leaf_tag().to_vec();
            words.extend(inner::words_of(&p.id));
            words.extend(statement_words(&p.statement).ok_or(FoldError::Statement)?);
            leaf = hash_words(&words);
        }
        list.extend(leaf);
    }
    Ok(hash_words(&list))
}

/// The circuit for `size` proofs.
fn build(
    shape: &Shape,
    head: [u32; 4],
    items: &[([u32; 8], Vec<u32>, &PoolProof)],
) -> Result<(Program, Values), (usize, BuildError)> {
    let mut b = Builder::default();
    let mut list: Vec<Word> = list_tag().iter().map(|v| b.fixed_word(*v)).collect();
    list.extend(head.map(|v| b.word(v)));
    for (i, (id, public, proof)) in items.iter().enumerate() {
        let mut leaf: Vec<Word> = leaf_tag().iter().map(|v| b.fixed_word(*v)).collect();
        leaf.extend(b.digest(id));
        let public: Vec<Word> = public.iter().map(|v| b.word(*v)).collect();
        leaf.extend(&public);
        inner::verify(&mut b, shape, &public, proof).map_err(|e| (i, e))?;
        list.extend(b.hash(&leaf));
    }
    for w in b.hash(&list) {
        b.publish(w);
    }
    b.finish().map_err(|e| (0, e))
}

/// Compresses. Needs no secrets: everything it reads is public.
pub struct Compactor {
    shape: Shape,
    size: usize,
    prover: Prover,
}

impl Compactor {
    /// For `size` payments a record; a power of two.
    pub fn new(size: usize) -> Result<Self, FoldError> {
        Self::with_settings(size, SETTINGS)
    }
    /// The same with other settings of the compressed proof, for
    /// measuring. Records made so are refused by a [`Checker::new`].
    #[doc(hidden)]
    pub fn with_settings(size: usize, settings: Settings) -> Result<Self, FoldError> {
        if !size.is_power_of_two() || size > 1024 {
            return Err(FoldError::Count);
        }
        let internal = |_| FoldError::Internal;
        let shape = Shape::new().map_err(internal)?;
        let blank = PoolProof::blank(&shape);
        let items: Vec<_> = (0..size)
            .map(|_| ([0; 8], vec![0; bhram_private::circuit::public::LEN], &blank))
            .collect();
        let (program, _) = build(&shape, [0; 4], &items).map_err(|_| FoldError::Internal)?;
        let prover = Prover::new(settings, domain(&settings, size), program)
            .map_err(|_| FoldError::Internal)?;
        Ok(Self { shape, size, prover })
    }
    pub fn key(&self) -> Result<Key, FoldError> {
        self.prover.key().map_err(|_| FoldError::Internal)
    }
    pub fn size(&self) -> usize {
        self.size
    }

    /// Check every raw proof, then compress them.
    pub fn compress(
        &self,
        epoch: u64,
        first: u32,
        payments: &[Payment],
        proofs: &[&Proof],
    ) -> Result<Record, FoldError> {
        let (_, values) = self.run(epoch, first, payments, proofs)?;
        let proof = self.prover.prove(&values).map_err(|_| FoldError::Internal)?;
        Ok(Record {
            system: HASH_STARK,
            version: VERSION,
            epoch,
            first,
            count: payments.len() as u32,
            proof,
        })
    }

    /// The values of the circuit, without a proof.
    #[doc(hidden)]
    pub fn run(
        &self,
        epoch: u64,
        first: u32,
        payments: &[Payment],
        proofs: &[&Proof],
    ) -> Result<(Program, Values), FoldError> {
        if payments.is_empty() || payments.len() > self.size || payments.len() != proofs.len() {
            return Err(FoldError::Count);
        }
        for (i, (p, proof)) in payments.iter().zip(proofs).enumerate() {
            bhram_private::second::verify(&p.statement, proof).map_err(|_| FoldError::BadRawProof(i))?;
        }
        self.run_unchecked(epoch, first, payments, proofs)
    }

    /// The same for raw proofs nobody checked. The circuit then holds
    /// false values. For tests that play a dishonest compactor.
    #[doc(hidden)]
    pub fn run_unchecked(
        &self,
        epoch: u64,
        first: u32,
        payments: &[Payment],
        proofs: &[&Proof],
    ) -> Result<(Program, Values), FoldError> {
        let mut parts = Vec::new();
        for (i, proof) in proofs.iter().enumerate() {
            let raw: RawProof =
                postcard::from_bytes(&proof.0).map_err(|_| FoldError::BadRawProof(i))?;
            parts.push(PoolProof::new(&self.shape, &raw).ok_or(FoldError::BadRawProof(i))?);
        }
        let mut items = Vec::new();
        for i in 0..self.size {
            let i = i.min(payments.len() - 1);
            let public = statement_words(&payments[i].statement).ok_or(FoldError::Statement)?;
            items.push((inner::words_of(&payments[i].id), public, &parts[i]));
        }
        let head = header(epoch, first, payments.len() as u32);
        let (program, values) = build(&self.shape, head, &items).map_err(|(i, e)| match e {
            BuildError::Unlucky => FoldError::Unlucky(i),
            BuildError::Program(_) => FoldError::Internal,
        })?;
        // The circuit must not depend on the values.
        if program != *self.prover.program() {
            return Err(FoldError::Internal);
        }
        Ok((program, values))
    }
    #[doc(hidden)]
    pub fn prover(&self) -> &Prover {
        &self.prover
    }
}

/// Checks records of every size it has a key for.
pub struct Checker {
    verifiers: Vec<(usize, Verifier)>,
}

impl Checker {
    /// `keys` are part of the program, never taken from a peer.
    pub fn new(keys: &[(usize, Key)]) -> Result<Self, FoldError> {
        Self::with_settings(keys, SETTINGS)
    }
    #[doc(hidden)]
    pub fn with_settings(keys: &[(usize, Key)], settings: Settings) -> Result<Self, FoldError> {
        let verifiers = keys
            .iter()
            .map(|(size, key)| {
                Ok((*size, Verifier::new(settings, &domain(&settings, *size), key)?))
            })
            .collect::<Result<_, SystemError>>()
            .map_err(|_| FoldError::Internal)?;
        Ok(Self { verifiers })
    }

    /// Accept `record` for exactly `payments`, which must be those of
    /// epoch `record.epoch` from position `record.first` on.
    pub fn check(&self, record: &Record, payments: &[Payment]) -> Result<(), FoldError> {
        if (record.system, record.version) != (HASH_STARK, VERSION) {
            return Err(FoldError::UnknownSystem);
        }
        if record.count as usize != payments.len() || payments.is_empty() {
            return Err(FoldError::Coverage);
        }
        // One size for each count: the smallest that fits.
        let (size, verifier) = self
            .verifiers
            .iter()
            .filter(|(size, _)| *size >= payments.len())
            .min_by_key(|(size, _)| *size)
            .ok_or(FoldError::Count)?;
        if record.proof.len() > MAX_RECORD_PROOF {
            return Err(FoldError::BadProof);
        }
        let public = digest(record.epoch, record.first, payments, *size)?;
        verifier
            .verify(&public, &record.proof)
            .map_err(|_| FoldError::BadProof)
    }
}

/// The same statement without compression: each raw proof, natively.
pub fn check_directly(payments: &[Payment], proofs: &[&Proof]) -> Result<(), FoldError> {
    if payments.len() != proofs.len() {
        return Err(FoldError::Coverage);
    }
    for (i, (p, proof)) in payments.iter().zip(proofs).enumerate() {
        bhram_private::second::verify(&p.statement, proof).map_err(|_| FoldError::BadRawProof(i))?;
    }
    Ok(())
}
