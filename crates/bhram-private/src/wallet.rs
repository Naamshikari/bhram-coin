//! Making pool transactions and finding one's notes. No network, no
//! files, no clock, no source of randomness: the caller hands in 32
//! fresh bytes from the operating system for every transaction.

use crate::body::{self, Body, SHIELD, TRANSFER, UNSHIELD};
use crate::circuit::DEPTH;
use crate::error::PoolError;
use crate::hash::{self, Digest};
use crate::keys::{PoolAddress, SpendingKey, ViewingKey};
use crate::proof::{self, Proof};
use crate::sealed::{NoteSecret, Scanner, Sealed};
use crate::trace::{InputWitness, OutputWitness, Witness};
use crate::tree::{empty, WalletTree, CAPACITY};
use bhram_core::hash::tagged_hash;
use bhram_core::{Amount, Encode, GenesisHash, Payload, Tx, TxIn, TxOut};
use rand_chacha::ChaCha20Rng;
use rand_core::{Rng, SeedableRng};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

/// The parts of a transaction that do not depend on the pool.
#[derive(Debug, Clone, Copy)]
pub struct Terms {
    pub network: GenesisHash,
    pub fee: Amount,
    pub valid_until: u64,
}

/// A note this wallet owns.
#[derive(Clone)]
pub struct OwnedNote {
    pub secret: NoteSecret,
    pub commitment: Digest,
    pub tree: u32,
    pub position: u32,
    pub nullifier: Digest,
}

/// Follows the pool through every pool transaction of every block, in
/// order, and keeps this wallet's notes. Rebuilt from the words alone by
/// replaying the chain.
pub struct PoolWallet {
    scanner: Scanner,
    view: ViewingKey,
    tree: WalletTree,
    /// Earlier, full trees that still hold a note of ours.
    old_trees: BTreeMap<u32, WalletTree>,
    unspent: BTreeMap<Digest, OwnedNote>,
}

impl PoolWallet {
    pub fn new(view: ViewingKey) -> Self {
        Self {
            scanner: Scanner::new(&view),
            view,
            tree: WalletTree::new(0),
            old_trees: BTreeMap::new(),
            unspent: BTreeMap::new(),
        }
    }

    /// Take in one pool transaction that is final on chain.
    pub fn apply(&mut self, body: &Body) {
        for n in &body.nullifiers {
            self.unspent.remove(n);
        }
        for (commitment, sealed) in body.commitments.iter().zip(&body.sealed) {
            if self.tree.count() >= CAPACITY {
                let next = WalletTree::new(self.tree.number.saturating_add(1));
                let full = core::mem::replace(&mut self.tree, next);
                self.old_trees.insert(full.number, full);
            }
            let (tree, position) = (self.tree.number, self.tree.count());
            self.tree.append(*commitment);
            let Some(secret) = self.scanner.open(commitment, sealed) else {
                continue;
            };
            // Change of nothing is not money.
            if secret.value == 0 {
                continue;
            }
            let nullifier = hash::nullifier(&self.view.nullifier_key, commitment, position, tree);
            self.unspent.insert(
                nullifier,
                OwnedNote {
                    secret,
                    commitment: *commitment,
                    tree,
                    position,
                    nullifier,
                },
            );
        }
        let unspent = &self.unspent;
        self.old_trees
            .retain(|n, _| unspent.values().any(|note| note.tree == *n));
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
        (self.tree.number, self.tree.root())
    }
    fn tree(&self, number: u32) -> Option<&WalletTree> {
        if number == self.tree.number {
            Some(&self.tree)
        } else {
            self.old_trees.get(&number)
        }
    }

    /// One or two notes worth at least `amount`: the smallest single
    /// note that is enough, else the smallest pair. If `None` but the
    /// balance is enough, merge notes first by paying oneself.
    pub fn choose(&self, amount: Amount) -> Option<Vec<OwnedNote>> {
        let mut notes: Vec<&OwnedNote> = self.notes().collect();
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
    pub fn transfer(
        &self,
        key: &SpendingKey,
        terms: &Terms,
        to: &PoolAddress,
        amount: Amount,
        entropy: &[u8; 32],
    ) -> Result<Tx, PoolError> {
        self.spend(
            key,
            terms,
            TRANSFER,
            Vec::new(),
            Some((to, amount)),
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
        entropy: &[u8; 32],
    ) -> Result<Tx, PoolError> {
        self.spend(key, terms, UNSHIELD, outputs, None, entropy)
    }

    fn spend(
        &self,
        key: &SpendingKey,
        terms: &Terms,
        kind: u8,
        outputs: Vec<TxOut>,
        pay: Option<(&PoolAddress, Amount)>,
        entropy: &[u8; 32],
    ) -> Result<Tx, PoolError> {
        let paid = pay.map_or(Amount::ZERO, |(_, a)| a);
        let public = Amount::sum(outputs.iter().map(|o| o.value))?.checked_add(terms.fee)?;
        let need = paid.checked_add(public)?;
        let notes = self.choose(need).ok_or(PoolError::NotEnough)?;
        let have = Amount::sum(
            notes
                .iter()
                .map(|n| Amount::from_micro(n.secret.value))
                .collect::<Result<Vec<_>, _>>()?,
        )?;
        let change = have.checked_sub(need)?;
        let own = key.address();
        let number = notes.first().map(|n| n.tree).ok_or(PoolError::NotEnough)?;
        let tree = self.tree(number).ok_or(PoolError::State)?;
        let spent = notes
            .iter()
            .map(|n| {
                Ok(InputWitness {
                    spend_key: key.spend,
                    nullifier_key: key.viewing_key().nullifier_key,
                    value: n.secret.value,
                    blinding: n.secret.blinding,
                    position: n.position,
                    path: tree.path(n.position).ok_or(PoolError::State)?,
                    dummy: false,
                })
            })
            .collect::<Result<Vec<_>, PoolError>>()?;
        let mut rng = rng(entropy, &key.spend);
        let made = [pay.unwrap_or((&own, Amount::ZERO)), (&own, change)];
        build(
            Plan {
                tx: Tx::new(
                    terms.network,
                    Payload::Module {
                        kind,
                        body: Vec::new(),
                    },
                    Vec::new(),
                    outputs,
                    terms.fee,
                    terms.valid_until,
                ),
                kind,
                root: tree.root(),
                tree: number,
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
pub fn shield(
    terms: &Terms,
    inputs: Vec<TxIn>,
    change: Vec<TxOut>,
    to: &PoolAddress,
    amount: Amount,
    entropy: &[u8; 32],
) -> Result<Tx, PoolError> {
    let mut rng = rng(entropy, &to.owner);
    build(
        Plan {
            tx: Tx::new(
                terms.network,
                Payload::Module {
                    kind: SHIELD,
                    body: Vec::new(),
                },
                inputs,
                change,
                terms.fee,
                terms.valid_until,
            ),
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

/// Fresh system randomness, hedged with a secret.
fn rng(entropy: &[u8; 32], secret: &Digest) -> ChaCha20Rng {
    ChaCha20Rng::from_seed(*Zeroizing::new(tagged_hash("pool-rng", &[entropy, secret])))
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
    let mut body = Body {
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
        proof: Proof(Vec::new()),
    };
    let mut tx = plan.tx;
    tx.payload = Payload::Module {
        kind: plan.kind,
        body: body.to_bytes(),
    };
    let (_, moves) = body::parse(&tx)?;
    let mut masks = Zeroizing::new([0u8; 32]);
    rng.fill_bytes(masks.as_mut_slice());
    body.proof = proof::prove(&body::statement(&tx, &body, &moves), &witness, &masks)?;
    tx.payload = Payload::Module {
        kind: plan.kind,
        body: body.to_bytes(),
    };
    Ok(tx)
}
