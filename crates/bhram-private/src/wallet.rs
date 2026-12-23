//! Making pool transactions and finding one's notes. No network, no
//! files, no clock, no source of randomness: the caller hands in 32
//! fresh bytes from the operating system for every transaction.

use crate::body::{self, Body, Compact, Forward, FORWARD, SHIELD, TRANSFER, UNSHIELD};
use crate::circuit::DEPTH;
use crate::error::PoolError;
use crate::hash::{self, Digest};
use crate::keys::{PoolAddress, SpendingKey, ViewingKey};
use crate::onetime;
use crate::proof;
use crate::sealed::{NoteSecret, Scanner, Sealed};
use crate::state::{Meta, END_MS};
use crate::trace::{InputWitness, OutputWitness, Witness};
use crate::tree::{empty, Frontier, Path, CAPACITY};
use bhram_core::encoding::{put_bytes, put_length};
use bhram_core::hash::tagged_hash;
use bhram_core::params::MAX_TX_LIFE_MS;
use bhram_core::{
    Amount, CoreError, Decode, Encode, GenesisHash, Payload, Reader, Tx, TxIn, TxOut,
};
use bhram_slip::NoteTag;
use rand_chacha::ChaCha20Rng;
use rand_core::{Rng, SeedableRng};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use zeroize::Zeroizing;

/// The parts of a transaction that do not depend on the pool. Its end is
/// public, so it follows one rule for every wallet and is nobody's choice.
#[derive(Debug, Clone, Copy)]
pub struct Terms {
    network: GenesisHash,
    fee: Amount,
    chain_ms: u64,
}
impl Terms {
    /// `chain_ms`: the time of the newest final block, never the device's
    /// clock. `fee`: [`Meta::fee`], or a higher step to replace a waiting
    /// payment of the same notes.
    pub fn at(network: GenesisHash, fee: Amount, chain_ms: u64) -> Self {
        Self {
            network,
            fee,
            chain_ms,
        }
    }
    /// The end: the next full hour and 22 more, within what the ledger
    /// allows even if the wallet's newest block is an hour old.
    pub fn valid_until_ms(&self) -> u64 {
        self.chain_ms
            .div_ceil(END_MS)
            .saturating_add(MAX_TX_LIFE_MS / END_MS - 2)
            .saturating_mul(END_MS)
    }
}

/// After a restore from the words, the wallet waits for the chain's time.
/// No new private payment is made before [`PoolWallet::restored_at`] has
/// been told it.
const HOLD_UNTIL_TOLD: u64 = u64::MAX;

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
    /// The number under which it is spent.
    pub nullifier: Digest,
    /// For a note with one-time keys, the tag it is made out to; its
    /// `nullifier` is then the note number. See [`crate::onetime`].
    pub tag: Option<NoteTag>,
}

/// Follows the pool through every payment, in order, and keeps this
/// wallet's notes, each with its path. Its size depends on the number of
/// own notes, not on the pool. Rebuilt from the words alone by going
/// through the chain again. Copying one is cheap enough to try a sync on
/// the copy and keep it only if [`PoolWallet::settle`] says so.
#[derive(Clone)]
pub struct PoolWallet {
    scanner: Arc<Scanner>,
    view: ViewingKey,
    tree: u32,
    frontier: Frontier,
    payments: u64,
    feed: Digest,
    unspent: BTreeMap<Digest, OwnedNote>,
    /// The tree payments are made from, as the pool's record says.
    anchor_tree: u32,
    anchor: Frontier,
    /// 0, or the block time (ms) up to which a payment sent before a
    /// restore may still be taken; [`HOLD_UNTIL_TOLD`] until it is known.
    hold: u64,
    /// [`SpendingKey::notes`], to find notes with one-time keys. Never
    /// saved; without it such notes are passed over.
    one_time: Option<Zeroizing<Digest>>,
    /// Numbers of own one-time notes that are spent. A second note on the
    /// same tag has the same number and is worth nothing.
    used: BTreeSet<Digest>,
}

const SAVED_VERSION: u8 = 4;
/// At least; a note with one-time keys has 64 more.
const SAVED_NOTE_BYTES: usize = 8 + 24 + 4 + 4 + 32 * DEPTH + 1;

impl PoolWallet {
    /// Restored from the words: begins at the pool's first payment, and
    /// makes no new payment until [`Self::restored_at`] has been told the
    /// chain's time and that payment could not be taken before every one
    /// sent earlier from these words has ended. That wait is at most
    /// [`MAX_TX_LIFE_MS`], 24 hours of block time. It is what keeps a payment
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
            anchor_tree: 0,
            anchor: Frontier::default(),
            hold: HOLD_UNTIL_TOLD,
            one_time: None,
            used: BTreeSet::new(),
        }
    }

    /// Find notes with one-time keys as well. Say it before the first
    /// payment is taken in, and again after loading a saved wallet.
    pub fn with_one_time(mut self, key: &SpendingKey) -> Self {
        self.one_time = Some(Zeroizing::new(key.notes));
        self
    }

    /// `chain_ms`, the time of the newest final block, once a restore has
    /// taken in every final payment up to it. Also for a wallet loaded from
    /// a backup that may be older than its last payment: call it then, and
    /// the same wait applies. Never shortens a wait already set.
    pub fn restored_at(&mut self, chain_ms: u64) {
        let until = chain_ms.saturating_add(MAX_TX_LIFE_MS);
        if self.hold == HOLD_UNTIL_TOLD || until > self.hold {
            self.hold = until;
        }
    }

    /// The first block time (ms) at which a new private payment may be
    /// taken, if the wallet is still waiting after a restore; `None` if it
    /// is not waiting, or no longer at `chain_ms`.
    pub fn waits_until(&self, chain_ms: u64) -> Option<u64> {
        match self.hold {
            0 => None,
            HOLD_UNTIL_TOLD => Some(HOLD_UNTIL_TOLD),
            h if chain_ms > h => None,
            h => Some(h.saturating_add(1)),
        }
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
            anchor_tree: record.anchor_tree,
            anchor: record.anchor.clone(),
            hold: 0,
            ..Self::new(view)
        }
    }

    /// Take in one pool transaction that is final on chain.
    pub fn apply(&mut self, body: &Body) {
        self.apply_compact(&Compact::of(body));
    }

    /// The same, without the proof. Compare with the chain afterwards:
    /// [`Self::settle`].
    pub fn apply_compact(&mut self, payment: &Compact) {
        self.feed = payment.chain(&self.feed);
        self.payments = self.payments.saturating_add(1);
        for n in &payment.nullifiers {
            if self.unspent.remove(n).is_some_and(|o| o.tag.is_some()) {
                self.used.insert(*n);
            }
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
                None => self.scanner.unseal(commitment, sealed),
            };
            // Change of nothing is not money.
            let Some(secret) = secret.filter(|s| s.value != 0) else {
                continue;
            };
            if secret.commitment(self.view.owner()) == *commitment {
                self.keep(secret, *commitment, self.tree, path);
            } else {
                self.keep_one_time(secret, *commitment, path);
            }
        }
    }
    fn keep_one_time(&mut self, secret: NoteSecret, commitment: Digest, path: Path) {
        let Some(notes) = &self.one_time else { return };
        let Some((tag, number)) = onetime::find(notes, &secret, &commitment) else {
            return;
        };
        // Of two notes on one tag only one can ever be spent: the dearer.
        let dearer = self
            .unspent
            .get(&number)
            .is_none_or(|old| old.secret.value < secret.value);
        if dearer && !self.used.contains(&number) {
            let note = OwnedNote {
                secret,
                commitment,
                tree: self.tree,
                path,
                nullifier: number,
                tag: Some(tag),
            };
            self.unspent.insert(number, note);
        }
    }

    /// For tests: `n` more notes of 1 micro-BHRAM each.
    #[cfg(test)]
    pub(crate) fn with_dust(&self, n: u32) -> Self {
        let mut w = self.clone();
        let some = self.unspent.values().next().cloned();
        for i in 0..n {
            let Some(mut note) = some.clone() else { break };
            note.secret.value = 1;
            note.nullifier[..5].copy_from_slice(&[&i.to_le_bytes()[..], &[255]].concat());
            w.unspent.insert(note.nullifier, note);
        }
        w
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
                tag: None,
            },
        );
    }

    pub fn viewing_key(&self) -> &ViewingKey {
        &self.view
    }
    /// Number of payments taken in; the next to ask a node for.
    pub fn payments(&self) -> u64 {
        self.payments
    }
    /// Whether this wallet has seen exactly the payments behind the
    /// pool's record: none missing, none added, moved or altered,
    /// encrypted notes included. If so, payments are made from the record's
    /// anchor from now on; if not, nothing changes.
    #[must_use]
    pub fn settle(&mut self, record: &Meta) -> bool {
        let same = self.payments == record.payments
            && self.feed == record.feed
            && self.tree == record.tree
            && self.frontier == record.frontier;
        if same {
            self.anchor_tree = record.anchor_tree;
            self.anchor = record.anchor.clone();
        }
        same
    }

    /// The way of a note to the root it can be spent from now; `None` if it
    /// came in after the anchor.
    pub(crate) fn way(&self, note: &OwnedNote) -> Option<Path> {
        if note.tree < self.tree || self.frontier.is_full() {
            // Nothing is added to that tree any more. Its last root stays.
            Some(note.path.clone())
        } else if note.tree == self.anchor_tree {
            note.path.back_to(&self.anchor)
        } else {
            None
        }
    }
    /// Own notes that can be spent now. The others can in about a minute.
    pub fn ready(&self) -> impl Iterator<Item = &OwnedNote> {
        self.notes().filter(|n| {
            n.tree < self.tree
                || self.frontier.is_full()
                || (n.tree == self.anchor_tree && n.path.position < self.anchor.count)
        })
    }

    /// Everything but the key, about 2 KB plus 1 KB per unspent note.
    /// Secret: it holds amounts and what opens the notes.
    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        // Reserved whole, so no unwiped copy is left by growing.
        let mut o = Zeroizing::new(Vec::with_capacity(
            2560 + self.unspent.len() * (SAVED_NOTE_BYTES + 64) + self.used.len() * 32,
        ));
        let out: &mut Vec<u8> = &mut o;
        out.push(SAVED_VERSION);
        out.extend_from_slice(&tagged_hash("pool-saved", &[self.view.owner()]));
        self.tree.encode(out);
        self.frontier.encode(out);
        self.payments.encode(out);
        out.extend_from_slice(&self.feed);
        self.anchor_tree.encode(out);
        self.anchor.encode(out);
        self.hold.encode(out);
        put_length(out, self.unspent.len());
        for n in self.unspent.values() {
            n.secret.value.encode(out);
            out.extend_from_slice(&n.secret.blinding);
            n.tree.encode(out);
            n.path.position.encode(out);
            for d in &n.path.siblings {
                out.extend_from_slice(d);
            }
            out.push(u8::from(n.tag.is_some()));
            if let Some(tag) = &n.tag {
                out.extend_from_slice(&tag.0);
                out.extend_from_slice(&n.nullifier);
            }
        }
        put_length(out, self.used.len());
        for n in &self.used {
            out.extend_from_slice(n);
        }
        o
    }

    /// Load what [`Self::to_bytes`] saved for the same key. Damaged bytes
    /// are an error or give a wallet that fails [`Self::settle`] or whose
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
        w.frontier = Decode::decode(&mut r)?;
        w.payments = r.u64()?;
        w.feed = r.array()?;
        w.anchor_tree = r.u32()?;
        w.anchor = Decode::decode(&mut r)?;
        w.hold = r.u64()?;
        let owner = *w.view.owner();
        // However many: whoever sends dust must not make a wallet that
        // cannot be loaded.
        let most = r.remaining() / SAVED_NOTE_BYTES;
        for _ in 0..r.length(most, "notes")? {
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
            if r.bool()? {
                let (tag, nullifier) = (r.array()?, r.array()?);
                let note = OwnedNote {
                    commitment: secret.commitment(&tag),
                    secret,
                    tree,
                    path,
                    nullifier,
                    tag: Some(NoteTag(tag)),
                };
                w.unspent.insert(nullifier, note);
            } else {
                let commitment = secret.commitment(&owner);
                w.keep(secret, commitment, tree, path);
            }
        }
        let most = r.remaining() / 32;
        for _ in 0..r.length(most, "used numbers")? {
            w.used.insert(r.array()?);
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

    /// One or two of the [`Self::ready`] notes worth at least `amount`: the
    /// smallest single note that is enough, else the smallest pair. If
    /// `None` but the balance is enough, wait a minute for new notes or
    /// merge notes by paying oneself.
    ///
    /// Notes whose nullifier is in `skip` are left out: those a payment
    /// under way already spends.
    pub fn choose(&self, amount: Amount, skip: &BTreeSet<Digest>) -> Option<Vec<OwnedNote>> {
        self.pick(amount, skip, false)
    }
    /// The same among the notes with one-time keys. One payment never
    /// spends both kinds: their proofs are different ones.
    pub fn choose_one_time(
        &self,
        amount: Amount,
        skip: &BTreeSet<Digest>,
    ) -> Option<Vec<OwnedNote>> {
        self.pick(amount, skip, true)
    }
    fn pick(
        &self,
        amount: Amount,
        skip: &BTreeSet<Digest>,
        one_time: bool,
    ) -> Option<Vec<OwnedNote>> {
        let mut trees: BTreeMap<u32, Vec<&OwnedNote>> = BTreeMap::new();
        let fits = |n: &&OwnedNote| n.tag.is_some() == one_time && !skip.contains(&n.nullifier);
        for n in self.ready().filter(fits) {
            trees.entry(n.tree).or_default().push(n);
        }
        let need = amount.micro();
        let order = |n: &OwnedNote| (n.secret.value, n.nullifier);
        let one = trees
            .values()
            .flatten()
            .filter(|n| n.secret.value >= need)
            .min_by_key(|n| order(n));
        if let Some(one) = one {
            return Some(vec![(*one).clone()]);
        }
        let mut best: Option<(u64, [&OwnedNote; 2])> = None;
        for notes in trees.values_mut() {
            notes.sort_by_key(|n| order(n));
            // From both ends to the middle: each step leaves out a note that
            // is in no better pair, so even a wallet full of dust is quick.
            let mut rest = notes.as_slice();
            while let [a, middle @ .., b] = rest {
                let sum = a.secret.value.saturating_add(b.secret.value);
                if sum < need {
                    rest = rest.get(1..).unwrap_or_default();
                    continue;
                }
                if best.as_ref().is_none_or(|(s, _)| sum < *s) {
                    best = Some((sum, [a, b]));
                }
                rest = rest
                    .get(..middle.len().saturating_add(1))
                    .unwrap_or_default();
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
        // Every payment sent before the restore ends by then, and no block
        // before the newest can take this one.
        if self.waits_until(terms.chain_ms).is_some() {
            return Err(PoolError::Rule(
                "restored wallet: no new private payment until every payment sent before the restore has expired",
            ));
        }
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
            [a] => a.tag.is_none(),
            [a, b] => {
                a.tag.is_none() && b.tag.is_none() && a.nullifier != b.nullifier && a.tree == b.tree
            }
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
        let ways = notes
            .iter()
            .map(|n| self.way(n))
            .collect::<Option<Vec<_>>>()
            .ok_or(PoolError::NotYet)?;
        let start = ways.first().ok_or(PoolError::NotEnough)?;
        let (tree, root) = (first.tree, start.root(&first.commitment));
        let spent = notes
            .iter()
            .zip(&ways)
            .map(|(n, way)| InputWitness {
                spend_key: key.spend,
                nullifier_key: key.viewing_key().nullifier_key,
                value: n.secret.value,
                blinding: n.secret.blinding,
                position: way.position,
                path: way.siblings,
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
            terms.valid_until_ms(),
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
        terms.valid_until_ms(),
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
