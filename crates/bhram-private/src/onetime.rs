//! The owner's side of notes with one-time keys: ask for money, prepare
//! ahead, pay at the tap.
//!
//! The payee's salt stands in the first 16 bytes of the note's blinding,
//! so it comes back to him inside the sealed note and a wallet restored
//! from its words finds its keys again. The blinding need not be secret
//! from him or random: the tag already is a random secret of the two.

use crate::circuit::DEPTH;
use crate::error::PoolError;
use crate::halves::{
    prove_spend, prove_tap, SpendPublic, SpendWitness, SpentNote, Statement2, TapWitness,
};
use crate::hash::Digest;
use crate::keys::{PoolAddress, SpendingKey};
use crate::pay::{sealed_hash, Evidence, Pay};
use crate::proof::Proof;
use crate::sealed::{NoteSecret, Sealed};
use crate::trace::OutputWitness;
use crate::wallet::PoolWallet;
use bhram_core::hash::tagged_hash;
use bhram_core::{Amount, GenesisHash};
use bhram_slip::note::{commitment, NoteKeys, NoteTag};
use bhram_slip::pen::{Book, Pen};
use bhram_slip::{NoteNumber, Payment};
use rand_chacha::ChaCha20Rng;
use rand_core::{Rng, SeedableRng};
use zeroize::Zeroizing;

fn salt_of(blinding: &[u8; 24]) -> [u8; 16] {
    let mut salt = [0; 16];
    salt.copy_from_slice(&blinding[..16]);
    salt
}

/// Is this sealed note made out to a tag of this wallet? Tag and number.
pub(crate) fn find(notes: &Digest, secret: &NoteSecret, cm: &Digest) -> Option<(NoteTag, Digest)> {
    let keys = NoteKeys::derive(notes, &salt_of(&secret.blinding));
    let tag = keys.tag();
    (commitment(&tag, secret.value, &secret.blinding) == *cm).then(|| (tag, keys.number().0))
}

/// What a payee gives to one payer for one payment. Never given twice: a
/// second note on the same tag could not be spent.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub tag: NoteTag,
    pub salt: [u8; 16],
    /// Where the sealed note goes. Its owner part is not used.
    pub to: PoolAddress,
}
impl Request {
    /// `fresh`: 16 new bytes from the operating system.
    pub fn new(key: &SpendingKey, fresh: &[u8; 16]) -> Self {
        // Hedged: with bad randomness two wallets still never share one.
        let mut salt = [0; 16];
        salt.copy_from_slice(&tagged_hash("pool-salt", &[&key.notes, fresh])[..16]);
        Self {
            tag: NoteKeys::derive(&key.notes, &salt).tag(),
            salt,
            to: key.address(),
        }
    }
}

/// The first half, made while the wallet is idle. Good until its root
/// leaves the pool's window, about a day. Secret: it shows which notes are
/// the wallet's and what they are worth. It cannot spend them.
pub struct Prepared {
    tree: u32,
    public: SpendPublic,
    /// For each spent note: value, `s`, salt of its keys.
    spent: [(u64, [u8; 24], [u8; 16]); 2],
    proof: Proof,
}
impl Prepared {
    pub fn numbers(&self) -> [Digest; 2] {
        self.public.numbers
    }
    pub fn root(&self) -> (u32, Digest) {
        (self.tree, self.public.root)
    }
    pub fn worth(&self) -> u64 {
        self.spent[0].0.saturating_add(self.spent[1].0)
    }
}

/// What the payer sends: transaction body, what goes beside it, and for
/// the payee alone what opens his note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paid {
    pub pay: Pay,
    pub evidence: Evidence,
    pub offer: bhram_slip::Offer,
}

/// Facts of the network at the moment of paying.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub network: GenesisHash,
    pub rules: [u8; 32],
    /// The step the chain asks for, [`crate::state::Meta::fee`].
    pub fee: Amount,
    /// Epoch after which nobody votes on it, at most 144 ahead.
    pub last_epoch: u64,
    /// The newest record the wallet has.
    pub record: u64,
}

fn rng(entropy: &[u8; 32], key: &SpendingKey, what: &[&[u8]]) -> ChaCha20Rng {
    let what = tagged_hash("pool-rng-what", what);
    ChaCha20Rng::from_seed(*Zeroizing::new(tagged_hash(
        "pool-rng-one-time",
        &[entropy, &key.notes, &what],
    )))
}
fn draw<const N: usize>(rng: &mut ChaCha20Rng) -> [u8; N] {
    let mut b = [0; N];
    rng.fill_bytes(&mut b);
    b
}

impl PoolWallet {
    /// Make the first half for one or two notes with one-time keys, by
    /// number, from the same tree, as [`Self::choose_one_time`] gives them.
    pub fn prepare(
        &self,
        key: &SpendingKey,
        notes: &[Digest],
        entropy: &[u8; 32],
    ) -> Result<Prepared, PoolError> {
        let bad = PoolError::Rule("one or two notes with one-time keys of one tree pay at once");
        let own = notes
            .iter()
            .map(|n| self.notes().find(|o| o.nullifier == *n))
            .collect::<Option<Vec<_>>>()
            .ok_or(PoolError::Spent)?;
        let fits = match own.as_slice() {
            [a] => a.tag.is_some(),
            [a, b] => {
                a.tag.is_some() && b.tag.is_some() && a.nullifier != b.nullifier && a.tree == b.tree
            }
            _ => false,
        };
        let first = own.first().filter(|_| fits).ok_or(bad)?;
        let mut rng = rng(entropy, key, &[&notes.concat()]);
        let mut spent = Vec::with_capacity(2);
        let mut root = None;
        for n in &own {
            let way = self.way(n).ok_or(PoolError::NotYet)?;
            root = Some(way.root(&n.commitment));
            spent.push(SpentNote {
                number: n.nullifier,
                value: n.secret.value,
                blinding: n.secret.blinding,
                tap: draw(&mut rng),
                position: way.position,
                path: way.siblings,
                dummy: false,
            });
        }
        if spent.len() == 1 {
            // Looks like any other from outside. Its keys are real: it
            // signs the slip as well.
            let blinding: [u8; 24] = draw(&mut rng);
            spent.push(SpentNote {
                number: NoteKeys::derive(&key.notes, &salt_of(&blinding)).number().0,
                value: 0,
                blinding,
                tap: draw(&mut rng),
                position: rng.next_u32() % crate::tree::CAPACITY,
                path: [[0; 32]; DEPTH],
                dummy: true,
            });
        }
        if rng.next_u32() & 1 == 1 {
            spent.swap(0, 1);
        }
        let notes: [SpentNote; 2] = spent.try_into().map_err(|_| PoolError::Prover)?;
        let w = SpendWitness {
            blind: bhram_slip::note::blind(&key.notes),
            notes,
        };
        let public = SpendPublic {
            root: root.ok_or(PoolError::NotEnough)?,
            numbers: [w.notes[0].number, w.notes[1].number],
            taps: [w.tap(0), w.tap(1)],
        };
        let masks: Zeroizing<[u8; 32]> = Zeroizing::new(draw(&mut rng));
        Ok(Prepared {
            tree: first.tree,
            proof: prove_spend(&public, &w, &masks)?,
            spent: [0, 1].map(|i: usize| {
                let n = &w.notes[i];
                (n.value, n.tap, salt_of(&n.blinding))
            }),
            public,
        })
    }
}

/// The second half and the slip, at the tap. `versions`: how often each
/// note was freed, in the order of [`Prepared::numbers`]; 0 for a dummy.
/// `pen` writes the slip down before it signs; an error of the pen means
/// that nothing left the wallet. After a crash send what was kept, never
/// make another.
#[allow(clippy::too_many_arguments)]
pub fn pay<B: Book>(
    key: &SpendingKey,
    prepared: &Prepared,
    to: &Request,
    amount: Amount,
    now: &Now,
    versions: [u8; 2],
    pen: &mut Pen<B>,
    entropy: &[u8; 32],
) -> Result<Paid, PoolError> {
    let change = Amount::from_micro(prepared.worth())?
        .checked_sub(amount.checked_add(now.fee)?)
        .map_err(|_| PoolError::NotEnough)?;
    let mut rng = rng(
        entropy,
        key,
        &[
            &prepared.numbers().concat(),
            &to.tag.0,
            &amount.micro().to_le_bytes(),
        ],
    );
    let back = Request::new(key, &draw(&mut rng));
    let mut made = Vec::with_capacity(2);
    for (to, value) in [(to, amount), (&back, change)] {
        let mut blinding = [0; 24];
        let (salt, rest) = blinding.split_at_mut(16);
        salt.copy_from_slice(&to.salt);
        rng.fill_bytes(rest);
        let secret = NoteSecret {
            value: value.micro(),
            blinding,
        };
        let address = PoolAddress {
            owner: to.tag.0,
            kem: to.to.kem.clone(),
            x25519: to.to.x25519,
        };
        let sealed = Sealed::seal(&address, &secret, &mut rng)?;
        let out = OutputWitness {
            owner: to.tag.0,
            value: value.micro(),
            blinding,
        };
        made.push((sealed, out));
    }
    // The place says nothing about which is the change.
    let output = (rng.next_u32() & 1) as u8;
    if output == 1 {
        made.swap(0, 1);
    }
    let [(seal_a, out_a), (seal_b, out_b)]: [(Sealed, OutputWitness); 2] =
        made.try_into().map_err(|_| PoolError::Prover)?;
    let paid = if output == 0 { &out_a } else { &out_b };
    let offer = bhram_slip::Offer {
        output,
        value: paid.value,
        r: paid.blinding,
    };
    let payment = Payment {
        network: now.network.0,
        rules: now.rules,
        tree: prepared.tree,
        root: prepared.public.root,
        spent: prepared.public.numbers.map(NoteNumber),
        taps: prepared.public.taps,
        made: [out_a.commitment(), out_b.commitment()],
        sealed: [sealed_hash(&seal_a), sealed_hash(&seal_b)],
        fee: now.fee.micro(),
    };
    let w = TapWitness {
        blind: bhram_slip::note::blind(&key.notes),
        spent: [0, 1].map(|i: usize| (prepared.spent[i].0, prepared.spent[i].1)),
        outputs: [out_a, out_b],
    };
    let masks: Zeroizing<[u8; 32]> = Zeroizing::new(draw(&mut rng));
    let tap = prove_tap(&Statement2::from(&payment), &w, &masks)?;
    let pay = Pay {
        payment,
        last_epoch: now.last_epoch,
        versions,
        sealed: [seal_a, seal_b],
    };
    // Last, when nothing else can fail.
    let keys = prepared
        .spent
        .map(|(_, _, salt)| NoteKeys::derive(&key.notes, &salt));
    let slip = pen.sign(pay.draft(), [&keys[0], &keys[1]], now.record)?;
    Ok(Paid {
        pay,
        evidence: Evidence {
            sigs: slip.sigs,
            spend: prepared.proof.clone(),
            tap,
        },
        offer,
    })
}
