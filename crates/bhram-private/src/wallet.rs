//! Making pool transactions and finding one's notes. No network, no
//! files, no clock, no source of randomness: the caller hands in 32
//! fresh bytes from the operating system for every transaction.

use crate::body::{self, Body, Compact, Forward, FORWARD, SHIELD, TRANSFER, UNSHIELD};
use crate::circuit::DEPTH;
use crate::error::PoolError;
use crate::hash::{self, Digest};
use crate::keys::{PoolAddress, SpendingKey, ViewingKey};
use crate::proof;
use crate::sealed::{NoteSecret, Scanner, Sealed};
use crate::state::Meta;
use crate::trace::{InputWitness, OutputWitness, Witness};
use crate::tree::{empty, Frontier, Path, CAPACITY};
use bhram_core::encoding::{put_bytes, put_length};
use bhram_core::hash::tagged_hash;
use bhram_core::{Amount, CoreError, Encode, GenesisHash, Payload, Reader, Tx, TxIn, TxOut};
use rand_chacha::ChaCha20Rng;
use rand_core::{Rng, SeedableRng};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use zeroize::Zeroizing;

/// The parts of a transaction that do not depend on the pool.
#[derive(Debug, Clone, Copy)]
pub struct Terms {
    pub network: GenesisHash,
    pub fee: Amount,
    pub valid_until: u64,
}

/// Money for another module of the ledger, see [`PoolWallet::forward`].
#[derive(Debug, Clone)]
pub struct ToModule {
    /// Its number in the ledger.
    pub to: u8,
    pub amount: Amount,
    /// What it is for, in that module's encoding.
    pub data: Vec<u8>,
    /// That module's own proof, if it wants one.
    pub proof: Vec<u8>,
}
/// Where a private payment goes.
enum Way<'a> {
    Transfer(&'a PoolAddress, Amount),
    Unshield(Vec<TxOut>),
    Forward(ToModule),
}

/// A note this wallet owns.
#[derive(Clone)]
pub struct OwnedNote {
    pub secret: NoteSecret,
    pub commitment: Digest,
    pub tree: u32,
    pub path: Path,
    pub nullifier: Digest,
}

/// Follows the pool through every payment, in order, and keeps this
/// wallet's notes, each with its path. Its size depends on the number of
/// own notes, not on the pool. Rebuilt from the words alone by going
/// through the chain again. Copying one is cheap enough to try a sync on
/// the copy and keep it only if [`PoolWallet::agrees`].
#[derive(Clone)]
pub struct PoolWallet {
    scanner: Arc<Scanner>,
    view: ViewingKey,
    tree: u32,
    frontier: Frontier,
    payments: u64,
    feed: Digest,
    unspent: BTreeMap<Digest, OwnedNote>,
}

const SAVED_VERSION: u8 = 1;
const SAVED_NOTE_BYTES: usize = 8 + 24 + 4 + 4 + 32 * DEPTH;
/// A saved wallet with more is refused; it would take a gigabyte.
const MAX_SAVED_NOTES: usize = 1 << 20;

impl PoolWallet {
    pub fn new(view: ViewingKey) -> Self {
        Self {
            scanner: Arc::new(Scanner::new(&view)),
            view,
            tree: 0,
            frontier: Frontier::default(),
            payments: 0,
            feed: [0; 32],
            unspent: BTreeMap::new(),
        }
    }

    /// For keys made just now, which nobody can have paid yet: begin at
    /// the pool's present record instead of its first payment. Never for
    /// restored words: earlier notes would stay unseen.
    pub fn starting_at(view: ViewingKey, record: &Meta) -> Self {
        Self {
            tree: record.tree,
            frontier: record.frontier.clone(),
            payments: record.payments,
            feed: record.feed,
            ..Self::new(view)
        }
    }

    /// Take in one pool transaction that is final on chain.
    pub fn apply(&mut self, body: &Body) {
        self.apply_compact(&Compact::of(body));
    }

    /// The same, without the proof. Compare with the chain afterwards:
    /// [`Self::agrees`].
    pub fn apply_compact(&mut self, payment: &Compact) {
        self.feed = payment.chain(&self.feed);
        self.payments = self.payments.saturating_add(1);
        for n in &payment.nullifiers {
            self.unspent.remove(n);
        }
        let mut open = payment
            .as_public()
            .map(|(owner, note)| (owner == *self.view.owner()).then_some(note));
        for (commitment, sealed) in payment.commitments.iter().zip(&payment.sealed) {
            if self.frontier.is_full() {
                self.tree = self.tree.saturating_add(1);
                self.frontier = Frontier::default();
            }
            let path = Path::of_next(&self.frontier);
            let Some(nodes) = self.frontier.append_nodes(*commitment) else {
                continue;
            };
            for note in self.unspent.values_mut().filter(|n| n.tree == self.tree) {
                note.path.grow(path.position, &nodes);
            }
            let secret = match &mut open {
                Some(public) => public.take(),
                None => self.scanner.open(commitment, sealed),
            };
            // Change of nothing is not money.
            if let Some(secret) = secret.filter(|s| s.value != 0) {
                self.keep(secret, *commitment, self.tree, path);
            }
        }
    }

    fn keep(&mut self, secret: NoteSecret, commitment: Digest, tree: u32, path: Path) {
        let nullifier = hash::nullifier(&self.view.nullifier_key, &commitment, path.position, tree);
        self.unspent.insert(
            nullifier,
            OwnedNote {
                secret,
                commitment,
                tree,
                path,
                nullifier,
            },
        );
    }

    /// Number of payments taken in; the next to ask a node for.
    pub fn payments(&self) -> u64 {
        self.payments
    }
    /// Whether this wallet has seen exactly the payments behind the
    /// pool's record: none missing, none added, moved or altered,
    /// encrypted notes included.
    pub fn agrees(&self, record: &Meta) -> bool {
        self.payments == record.payments
            && self.feed == record.feed
            && self.tree == record.tree
            && self.frontier == record.frontier
    }

    /// Everything but the key, about 1 KB plus 1 KB per unspent note.
    /// Secret: it holds amounts and what opens the notes.
    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        // Reserved whole, so no unwiped copy is left by growing.
        let mut o = Zeroizing::new(Vec::with_capacity(
            2048 + self.unspent.len() * SAVED_NOTE_BYTES,
        ));
        let out: &mut Vec<u8> = &mut o;
        out.push(SAVED_VERSION);
        out.extend_from_slice(&tagged_hash("pool-saved", &[self.view.owner()]));
        self.tree.encode(out);
        self.frontier.count.encode(out);
        for d in &self.frontier.left {
            out.extend_from_slice(d);
        }
        out.extend_from_slice(&self.frontier.root);
        self.payments.encode(out);
        out.extend_from_slice(&self.feed);
        put_length(out, self.unspent.len());
        for n in self.unspent.values() {
            n.secret.value.encode(out);
            out.extend_from_slice(&n.secret.blinding);
            n.tree.encode(out);
            n.path.position.encode(out);
            for d in &n.path.siblings {
                out.extend_from_slice(d);
            }
        }
        o
    }

    /// Load what [`Self::to_bytes`] saved for the same key. Damaged bytes
    /// are an error or give a wallet that fails [`Self::agrees`] or whose
    /// payments are refused; they never panic.
    pub fn from_bytes(bytes: &[u8], view: ViewingKey) -> Result<Self, PoolError> {
        let mut r = Reader::new(bytes);
        let mut w = Self::new(view);
        if r.u8()? != SAVED_VERSION {
            return Err(CoreError::Invalid("version of saved pool").into());
        }
        if r.array()? != tagged_hash("pool-saved", &[w.view.owner()]) {
            return Err(PoolError::BadKey);
        }
        w.tree = r.u32()?;
        w.frontier.count = r.u32()?;
        for d in &mut w.frontier.left {
            *d = r.array()?;
        }
        w.frontier.root = r.array()?;
        w.payments = r.u64()?;
        w.feed = r.array()?;
        let owner = *w.view.owner();
        for _ in 0..r.length(MAX_SAVED_NOTES, "notes")? {
            let secret = NoteSecret {
                value: r.u64()?,
                blinding: r.array()?,
            };
            let tree = r.u32()?;
            let mut path = Path {
                position: r.u32()?,
                siblings: [[0; 32]; DEPTH],
            };
            for d in &mut path.siblings {
                *d = r.array()?;
            }
            let commitment = secret.commitment(&owner);
            w.keep(secret, commitment, tree, path);
        }
        if r.remaining() != 0 {
            return Err(CoreError::TrailingBytes.into());
        }
        w.balance()?;
        Ok(w)
    }

    pub fn notes(&self) -> impl Iterator<Item = &OwnedNote> {
        self.unspent.values()
    }
    pub fn balance(&self) -> Result<Amount, PoolError> {
        self.notes().try_fold(Amount::ZERO, |sum, n| {
            Ok(sum.checked_add(Amount::from_micro(n.secret.value)?)?)
        })
    }
    pub fn root(&self) -> (u32, Digest) {
        (self.tree, self.frontier.root)
    }

    /// One or two notes worth at least `amount`: the smallest single
    /// note that is enough, else the smallest pair. If `None` but the
    /// balance is enough, merge notes first by paying oneself.
    ///
    /// Notes whose nullifier is in `skip` are left out: those a payment
    /// under way already spends.
    pub fn choose(&self, amount: Amount, skip: &BTreeSet<Digest>) -> Option<Vec<OwnedNote>> {
        let mut notes: Vec<&OwnedNote> = self
            .notes()
            .filter(|n| !skip.contains(&n.nullifier))
            .collect();
        notes.sort_by_key(|n| (n.secret.value, n.nullifier));
        let need = amount.micro();
        if let Some(one) = notes.iter().find(|n| n.secret.value >= need) {
            return Some(vec![(*one).clone()]);
        }
        let mut best: Option<(u64, [&OwnedNote; 2])> = None;
        for (i, a) in notes.iter().enumerate() {
            let partner = notes.iter().skip(i + 1).find(|b| {
                b.tree == a.tree && a.secret.value.saturating_add(b.secret.value) >= need
            });
            if let Some(b) = partner {
                let sum = a.secret.value.saturating_add(b.secret.value);
                if best.as_ref().is_none_or(|(s, _)| sum < *s) {
                    best = Some((sum, [a, b]));
                }
            }
        }
        best.map(|(_, pair)| pair.into_iter().cloned().collect())
    }

    /// Pay `amount` privately to `to`; change comes back privately.
    /// Spends exactly `notes`, one or two of this wallet's by nullifier
    /// and from the same tree, as [`Self::choose`] gives them.
    pub fn transfer(
        &self,
        key: &SpendingKey,
        terms: &Terms,
        to: &PoolAddress,
        amount: Amount,
        notes: &[Digest],
        entropy: &[u8; 32],
    ) -> Result<Tx, PoolError> {
        let way = Way::Transfer(to, amount);
        self.spend(key, terms, way, notes, entropy)
    }

    /// Pay out of the pool to ordinary outputs. Their amounts and owners
    /// are public; which private notes paid is not.
    pub fn unshield(
        &self,
        key: &SpendingKey,
        terms: &Terms,
        outputs: Vec<TxOut>,
        notes: &[Digest],
        entropy: &[u8; 32],
    ) -> Result<Tx, PoolError> {
        self.spend(key, terms, Way::Unshield(outputs), notes, entropy)
    }

    /// Pay another module of the ledger. Amount and purpose are public;
    /// which private notes paid is not.
    pub fn forward(
        &self,
        key: &SpendingKey,
        terms: &Terms,
        what: ToModule,
        notes: &[Digest],
        entropy: &[u8; 32],
    ) -> Result<Tx, PoolError> {
        self.spend(key, terms, Way::Forward(what), notes, entropy)
    }

    fn spend(
        &self,
        key: &SpendingKey,
        terms: &Terms,
        way: Way<'_>,
        chosen: &[Digest],
        entropy: &[u8; 32],
    ) -> Result<Tx, PoolError> {
        let (kind, outputs, pay, forward) = match way {
            Way::Transfer(to, amount) => (TRANSFER, Vec::new(), Some((to, amount)), None),
            Way::Unshield(outputs) => (UNSHIELD, outputs, None, None),
            Way::Forward(what) => (FORWARD, Vec::new(), None, Some(what)),
        };
        let paid = pay.map_or(Amount::ZERO, |(_, a)| a);
        let sent = forward.as_ref().map_or(Amount::ZERO, |f| f.amount);
        let public = Amount::sum(outputs.iter().map(|o| o.value))?.checked_add(terms.fee)?;
        let need = paid.checked_add(sent)?.checked_add(public)?;
        let notes = chosen
            .iter()
            .map(|n| self.unspent.get(n))
            .collect::<Option<Vec<_>>>()
            .ok_or(PoolError::Spent)?;
        let fits = match notes.as_slice() {
            [_] => true,
            [a, b] => a.nullifier != b.nullifier && a.tree == b.tree,
            _ => false,
        };
        if !fits {
            return Err(PoolError::Rule("one or two notes of one tree pay at once"));
        }
        let have = Amount::sum(
            notes
                .iter()
                .map(|n| Amount::from_micro(n.secret.value))
                .collect::<Result<Vec<_>, _>>()?,
        )?;
        let change = have.checked_sub(need).map_err(|_| PoolError::NotEnough)?;
        let own = key.address();
        let first = notes.first().ok_or(PoolError::NotEnough)?;
        let (tree, root) = (first.tree, first.path.root(&first.commitment));
        let spent = notes
            .iter()
            .map(|n| InputWitness {
                spend_key: key.spend,
                nullifier_key: key.viewing_key().nullifier_key,
                value: n.secret.value,
                blinding: n.secret.blinding,
                position: n.path.position,
                path: n.path.siblings,
                dummy: false,
            })
            .collect();
        let tx = Tx::new(
            terms.network,
            Payload::Module {
                kind,
                body: Vec::new(),
            },
            Vec::new(),
            outputs,
            terms.fee,
            terms.valid_until,
        );
        let paid_to = match (&pay, &forward) {
            (Some((to, _)), _) => to.to_bytes(),
            (_, Some(f)) => [&[f.to], f.data.as_slice()].concat(),
            _ => Vec::new(),
        };
        let mut rng = rng(
            entropy,
            &key.spend,
            &[
                &paid_to,
                &paid.checked_add(sent)?.to_bytes(),
                &chosen.concat(),
            ],
            &tx,
        );
        let made = [pay.unwrap_or((&own, Amount::ZERO)), (&own, change)];
        build(
            Plan {
                tx,
                kind,
                root,
                tree,
                spent,
                made,
                deposit: Amount::ZERO,
                forward,
            },
            &mut rng,
        )
    }
}

/// Move `amount` from ordinary notes into the pool, to `to`. `inputs`
/// must be worth `amount` + `change` + fee. Returns the transaction with
/// its proof; the owners of the inputs still have to sign it.
///
/// `payer` is any key of the depositor. It only strengthens `entropy`: if
/// that were weak, nobody without the payer's words could test which
/// address was paid.
pub fn shield(
    payer: &SpendingKey,
    terms: &Terms,
    inputs: Vec<TxIn>,
    change: Vec<TxOut>,
    to: &PoolAddress,
    amount: Amount,
    entropy: &[u8; 32],
) -> Result<Tx, PoolError> {
    let tx = Tx::new(
        terms.network,
        Payload::Module {
            kind: SHIELD,
            body: Vec::new(),
        },
        inputs,
        change,
        terms.fee,
        terms.valid_until,
    );
    let paid = [to.to_bytes(), amount.to_bytes()];
    let mut rng = rng(entropy, &payer.spend, &[&paid[0], &paid[1]], &tx);
    build(
        Plan {
            tx,
            kind: SHIELD,
            root: empty()[DEPTH],
            tree: 0,
            spent: Vec::new(),
            made: [(to, amount), (to, Amount::ZERO)],
            deposit: amount,
            forward: None,
        },
        &mut rng,
    )
}

/// Fresh system randomness, hedged with a secret and with everything that
/// is being paid. If `entropy` repeats, two different payments still use
/// unrelated numbers; if it is known, an outsider still lacks the secret.
fn rng(entropy: &[u8; 32], secret: &Digest, payment: &[&[u8]], tx: &Tx) -> ChaCha20Rng {
    let what = tagged_hash("pool-rng-payment", payment);
    ChaCha20Rng::from_seed(*Zeroizing::new(tagged_hash(
        "pool-rng",
        &[entropy, secret, &what, &tx.hash().0],
    )))
}

struct Plan<'a> {
    tx: Tx,
    kind: u8,
    root: Digest,
    tree: u32,
    spent: Vec<InputWitness>,
    made: [(&'a PoolAddress, Amount); 2],
    deposit: Amount,
    forward: Option<ToModule>,
}

/// Looks like any other input from outside: fresh keys, worth nothing.
fn dummy(rng: &mut ChaCha20Rng) -> InputWitness {
    let mut random = || {
        let mut b = [0u8; 32];
        rng.fill_bytes(&mut b);
        b
    };
    let (spend_key, nullifier_key) = (random(), random());
    let mut blinding = [0u8; 24];
    rng.fill_bytes(&mut blinding);
    InputWitness {
        spend_key,
        nullifier_key,
        value: 0,
        blinding,
        position: rng.next_u32() % CAPACITY,
        path: [[0; 32]; DEPTH],
        dummy: true,
    }
}

fn build(plan: Plan<'_>, rng: &mut ChaCha20Rng) -> Result<Tx, PoolError> {
    let mut spent = plan.spent.into_iter();
    let mut inputs = [
        spent.next().unwrap_or_else(|| dummy(rng)),
        spent.next().unwrap_or_else(|| dummy(rng)),
    ];
    let mut made = plan.made;
    // Places say nothing about which is real or which is change.
    let coin = rng.next_u32();
    if coin & 1 == 1 {
        inputs.swap(0, 1);
    }
    if coin & 2 == 2 {
        made.swap(0, 1);
    }
    let mut note = |(to, value): (&PoolAddress, Amount)| {
        let mut secret = NoteSecret {
            value: value.micro(),
            blinding: [0; 24],
        };
        rng.fill_bytes(&mut secret.blinding);
        let sealed = Sealed::seal(to, &secret, rng)?;
        let output = OutputWitness {
            owner: to.owner,
            value: secret.value,
            blinding: secret.blinding,
        };
        Ok::<_, PoolError>((sealed, output))
    };
    let [(sealed_a, out_a), (sealed_b, out_b)] = [note(made[0])?, note(made[1])?];
    let witness = Witness {
        inputs,
        outputs: [out_a, out_b],
    };
    let body = Body {
        root: plan.root,
        tree: plan.tree,
        nullifiers: [
            witness.inputs[0].nullifier(plan.tree),
            witness.inputs[1].nullifier(plan.tree),
        ],
        commitments: [
            witness.outputs[0].commitment(),
            witness.outputs[1].commitment(),
        ],
        sealed: [sealed_a, sealed_b],
        deposit: plan.deposit,
    };
    let mut tx = plan.tx;
    let (bytes, theirs) = match plan.forward {
        None => (body.to_bytes(), None),
        Some(ToModule {
            to,
            amount,
            data,
            proof,
        }) => {
            let f = Forward {
                body: body.clone(),
                to,
                amount,
                data,
            };
            (f.to_bytes(), Some(proof))
        }
    };
    tx.payload = Payload::Module {
        kind: plan.kind,
        body: bytes,
    };
    let (_, moves) = body::parse(&tx)?;
    let mut masks = Zeroizing::new([0u8; 32]);
    rng.fill_bytes(masks.as_mut_slice());
    let proof = proof::prove(&body::statement(&tx, &body, &moves), &witness, &masks)?;
    tx.proof = bhram_core::ModuleProof::Raw(match theirs {
        None => proof.0,
        Some(theirs) => {
            let mut both = Vec::with_capacity(4 + proof.0.len() + theirs.len());
            put_bytes(&mut both, &proof.0);
            both.extend_from_slice(&theirs);
            both
        }
    });
    Ok(tx)
}
