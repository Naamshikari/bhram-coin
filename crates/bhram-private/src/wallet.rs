//! Making pool transactions and finding one's notes. No network, no
//! files, no clock, no source of randomness: the caller hands in 32
//! fresh bytes from the operating system for every transaction.

use crate::body::{self, Body, Compact, SHIELD, TRANSFER, UNSHIELD};
use crate::circuit::DEPTH;
use crate::error::PoolError;
use crate::hash::{self, Digest};
use crate::keys::{PoolAddress, SpendingKey, ViewingKey};
use crate::proof;
use crate::sealed::{NoteSecret, Scanner, Sealed};
use crate::state::{Meta, MAX_VALIDITY};
use crate::trace::{InputWitness, OutputWitness, Witness};
use crate::tree::{empty, Frontier, Path, CAPACITY};
use bhram_core::encoding::put_length;
use bhram_core::hash::tagged_hash;
use bhram_core::{Amount, CoreError, Encode, GenesisHash, Payload, Reader, Tx, TxIn, TxOut};
use rand_chacha::ChaCha20Rng;
use rand_core::{Rng, SeedableRng};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use zeroize::Zeroizing;

/// The parts of a transaction that do not depend on the pool.
/// `valid_until` must be set: the pool refuses 0 and anything more than
/// [`MAX_VALIDITY`] blocks above the block that takes it.
#[derive(Debug, Clone, Copy)]
pub struct Terms {
    pub network: GenesisHash,
    pub fee: Amount,
    pub valid_until: u64,
}
impl Terms {
    /// Valid for as long as the pool allows, from the chain's present
    /// height `tip`.
    pub fn at(network: GenesisHash, fee: Amount, tip: u64) -> Self {
        Self {
            network,
            fee,
            valid_until: tip.saturating_add(MAX_VALIDITY),
        }
    }
    fn check(&self) -> Result<(), PoolError> {
        if self.valid_until == 0 {
            return Err(PoolError::Rule("a pool transaction must have valid_until"));
        }
        Ok(())
    }
}

/// A payment this wallet's own key made, found on chain: one of its
/// notes was spent there. After a restore from the words this is how the
/// user learns of payments sent before, so as not to make them again.
/// Whom it paid is not on chain in a form this wallet can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnSpend {
    /// Index of the pool payment, as [`PoolWallet::payments`] counts.
    pub payment: u64,
    /// Value of own notes spent, less own notes made, in micro-BHRAM:
    /// what went to others and to the fee.
    pub out: u64,
}

/// After a restore from the words, the wallet waits for the chain's
/// height. No new private payment is made before
/// [`PoolWallet::restored_at`] has been told it.
const HOLD_UNTIL_TOLD: u64 = u64::MAX;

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
    /// 0, or the height up to which a payment sent before a restore may
    /// still be mined; [`HOLD_UNTIL_TOLD`] until the height is known.
    hold: u64,
    own_spends: Vec<OwnSpend>,
}

const SAVED_VERSION: u8 = 2;
/// More own payments than this are not kept in a saved wallet.
const MAX_SAVED_SPENDS: usize = 1 << 20;
const SAVED_NOTE_BYTES: usize = 8 + 24 + 4 + 4 + 32 * DEPTH;
/// A saved wallet with more is refused; it would take a gigabyte.
const MAX_SAVED_NOTES: usize = 1 << 20;

impl PoolWallet {
    /// Restored from the words: begins at the pool's first payment, and
    /// makes no new payment until [`Self::restored_at`] has been told the
    /// height and that payment could not be mined before every one sent
    /// earlier from these words has expired. That wait is at most
    /// [`MAX_VALIDITY`] blocks, a day or less. It is what keeps a payment
    /// the lost wallet had already sent from being paid a second time
    /// (notes/wallets/paying-once.md of note 000012: link or wait).
    pub fn new(view: ViewingKey) -> Self {
        Self {
            scanner: Arc::new(Scanner::new(&view)),
            view,
            tree: 0,
            frontier: Frontier::default(),
            payments: 0,
            feed: [0; 32],
            unspent: BTreeMap::new(),
            hold: HOLD_UNTIL_TOLD,
            own_spends: Vec::new(),
        }
    }

    /// The chain's height `tip` once a restore has taken in every final
    /// payment up to it. Also for a wallet loaded from a backup that may
    /// be older than its last payment: call it then, and the same wait
    /// applies. Never shortens a wait already set.
    pub fn restored_at(&mut self, tip: u64) {
        let until = tip.saturating_add(MAX_VALIDITY);
        if self.hold == HOLD_UNTIL_TOLD || until > self.hold {
            self.hold = until;
        }
    }

    /// The first height at which a new private payment may be taken by a
    /// block, if the wallet is still waiting after a restore; `None` if it
    /// is not waiting, or no longer at `tip`.
    pub fn waits_until(&self, tip: u64) -> Option<u64> {
        match self.hold {
            0 => None,
            HOLD_UNTIL_TOLD => Some(HOLD_UNTIL_TOLD),
            h if tip > h => None,
            h => Some(h.saturating_add(1)),
        }
    }

    /// Own payments found on chain, oldest first.
    pub fn own_spends(&self) -> &[OwnSpend] {
        &self.own_spends
    }

    /// For keys made just now, from the pool's first payment: such keys
    /// cannot have sent anything, so there is nothing to wait for.
    pub fn for_new_keys(view: ViewingKey) -> Self {
        Self {
            hold: 0,
            ..Self::new(view)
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
            hold: 0,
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
        let index = self.payments;
        self.payments = self.payments.saturating_add(1);
        let mut spent: u64 = 0;
        for n in &payment.nullifiers {
            if let Some(note) = self.unspent.remove(n) {
                spent = spent.saturating_add(note.secret.value);
            }
        }
        let mut returned: u64 = 0;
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
                returned = returned.saturating_add(secret.value);
                self.keep(secret, *commitment, self.tree, path);
            }
        }
        if spent > 0 {
            self.own_spends.push(OwnSpend {
                payment: index,
                out: spent.saturating_sub(returned),
            });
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
        self.hold.encode(out);
        put_length(out, self.own_spends.len());
        for s in &self.own_spends {
            s.payment.encode(out);
            s.out.encode(out);
        }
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
        w.hold = r.u64()?;
        for _ in 0..r.length(MAX_SAVED_SPENDS, "own payments")? {
            w.own_spends.push(OwnSpend {
                payment: r.u64()?,
                out: r.u64()?,
            });
        }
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
        self.spend(
            key,
            terms,
            TRANSFER,
            Vec::new(),
            Some((to, amount)),
            notes,
            entropy,
        )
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
        self.spend(key, terms, UNSHIELD, outputs, None, notes, entropy)
    }

    #[allow(clippy::too_many_arguments)]
    fn spend(
        &self,
        key: &SpendingKey,
        terms: &Terms,
        kind: u8,
        outputs: Vec<TxOut>,
        pay: Option<(&PoolAddress, Amount)>,
        chosen: &[Digest],
        entropy: &[u8; 32],
    ) -> Result<Tx, PoolError> {
        terms.check()?;
        // A block may take this from valid_until - MAX_VALIDITY on; that
        // must lie above every height at which a payment sent before the
        // restore could still be mined.
        if self.hold != 0 && terms.valid_until.saturating_sub(MAX_VALIDITY) <= self.hold {
            return Err(PoolError::Rule(
                "restored wallet: no new private payment until every payment sent before the restore has expired",
            ));
        }
        let paid = pay.map_or(Amount::ZERO, |(_, a)| a);
        let public = Amount::sum(outputs.iter().map(|o| o.value))?.checked_add(terms.fee)?;
        let need = paid.checked_add(public)?;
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
        let paid_to = pay.map(|(to, _)| to.to_bytes()).unwrap_or_default();
        let mut rng = rng(
            entropy,
            &key.spend,
            &[&paid_to, &paid.to_bytes(), &chosen.concat()],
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
    terms.check()?;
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
    tx.payload = Payload::Module {
        kind: plan.kind,
        body: body.to_bytes(),
    };
    let (_, moves) = body::parse(&tx)?;
    let mut masks = Zeroizing::new([0u8; 32]);
    rng.fill_bytes(masks.as_mut_slice());
    let proof = proof::prove(&body::statement(&tx, &body, &moves), &witness, &masks)?;
    tx.proof = bhram_core::ModuleProof::Raw(proof.0);
    Ok(tx)
}
