//! A small chain driven by hand: real keys, real signatures, real blocks.
#![allow(dead_code)]
use bhram_core::*;
use bhram_ledger::checking::{CheckItem, CheckTask};
use bhram_ledger::duty::{EpochColumns, EpochRecord, Lane};
use bhram_ledger::params::*;
use bhram_ledger::*;
use bhram_core::ModuleProof;
use std::sync::Arc;

/// How long a test's transaction stays valid.
pub const LIFE: u64 = bhram_core::params::MAX_TX_LIFE_MS;
pub const T0: u64 = 1_800_000_000_000;
/// Number of the first leader chains of a network that starts then.
pub const FIRST: u32 = 30_000_000;

pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

pub fn key(kind: u8, i: u8) -> Arc<KeyPair> {
    let mut s = [kind; 32];
    s[1] = i;
    Arc::new(KeyPair::from_seed(&s, role(kind)).unwrap())
}
/// Kinds 1, 5 and 8 are voting keys, all others wallets.
fn role(kind: u8) -> KeyRole {
    match kind {
        1 | 5 | 8 => KeyRole::Validator,
        _ => KeyRole::Wallet,
    }
}
type Chains = std::collections::BTreeMap<(OwnerCommit, u32, u64), Arc<ChainSecret>>;
/// Making one costs a million hashes, so each is made once.
pub fn secret(k: &KeyPair, number: u32, first: u64) -> Arc<ChainSecret> {
    static MADE: std::sync::Mutex<Chains> = std::sync::Mutex::new(Chains::new());
    let id = (k.commit(), number, first);
    if let Some(c) = MADE.lock().unwrap().get(&id) {
        return c.clone();
    }
    let c = Arc::new(k.leader_chain(number, first));
    MADE.lock().unwrap().insert(id, c.clone());
    c
}
pub fn amt(micro: u64) -> Amount {
    Amount::from_micro(micro).unwrap()
}
pub fn bhram(n: u64) -> Amount {
    amt(n * MICRO_PER_BHRAM)
}

pub struct Chain {
    pub genesis: Genesis,
    pub ledger: Ledger,
    pub blocks: Vec<(Block, Commit)>,
    /// Every validator key that can sign, present or future.
    pub signers: Vec<Arc<KeyPair>>,
    /// Members that stay silent.
    pub silent: Vec<OwnerCommit>,
    pub last_receipt: Option<Receipt>,
}

impl Chain {
    /// `n` founding validators, keys (1,i), owned by wallets (2,i).
    pub fn new(n: u8, epoch_ms: u64) -> Self {
        let signers: Vec<_> = (0..n).map(|i| key(1, i)).collect();
        let genesis = Genesis {
            time_ms: T0,
            epoch_ms,
            validators: (0..n)
                .map(|i| GenesisValidator {
                    keys: signers[i as usize].public().clone(),
                    chain: *secret(&signers[i as usize], FIRST, 1).public(),
                    owner: key(2, i).commit(),
                })
                .collect(),
            modules: vec![],
            zone: None,
            outside: 0,
        };
        let ledger = Ledger::genesis(&genesis).unwrap();
        Self {
            genesis,
            ledger,
            blocks: vec![],
            signers,
            silent: vec![],
            last_receipt: None,
        }
    }
    pub fn net(&self) -> GenesisHash {
        self.ledger.genesis_hash()
    }
    pub fn commit_for(&self, b: &Block) -> Commit {
        let set = self.ledger.validators_at(b.header.height).unwrap();
        let votes: Vec<Vote> = self
            .signers
            .iter()
            .filter(|k| set.get(&k.commit()).is_some() && !self.silent.contains(&k.commit()))
            .map(|k| {
                Vote::sign(
                    k,
                    &self.net(),
                    VoteKind::Precommit,
                    b.header.height,
                    0,
                    Some(b.hash()),
                    None,
                )
                .unwrap()
            })
            .collect();
        Commit::from_votes(b.header.height, 0, b.hash(), votes).unwrap()
    }
    pub fn build(&self, gap_ms: u64, txs: &[Tx]) -> (Option<Block>, Vec<(TxHash, Error)>) {
        let h = self.ledger.height() + 1;
        let set = self.ledger.validators_at(h).unwrap();
        let p = set.proposer(&self.net(), h, 0).id;
        self.ledger
            .build_block(
                self.ledger.time_ms() + gap_ms,
                p,
                self.reveal(&p),
                None,
                self.parent(),
                txs,
            )
            .unwrap()
    }
    /// The leader's element for the next block.
    pub fn reveal(&self, leader: &OwnerCommit) -> Hash32 {
        let k = self.signers.iter().find(|k| k.commit() == *leader);
        let c = self.ledger.leader_chain(leader).expect("a chain");
        secret(k.expect("the leader's key"), c.number, c.first_height)
            .reveal(self.ledger.height() + 1)
            .unwrap()
    }
    pub fn parent(&self) -> Option<ParentCommit> {
        self.blocks.last().map(|b| b.1.split().0)
    }
    pub fn sigs(&self) -> Option<CommitSigs> {
        self.blocks.last().map(|b| b.1.split().1)
    }
    pub fn try_block(&mut self, b: &Block) -> bhram_ledger::Result<Receipt> {
        let sigs = self.sigs();
        self.ledger.apply_block(b, Parent::Signed(sigs.as_ref()))
    }
    /// A chain this key can register now.
    pub fn chain_for(&self, k: &KeyPair) -> LeaderChain {
        let known = self.ledger.validator_info();
        if let Some(v) = known.iter().find(|v| v.key == k.commit()) {
            return v.chain;
        }
        // Rounded, so tests can share the work.
        let first = (self.ledger.height() + CHAIN_LEAD_HEIGHTS + 2).next_multiple_of(64);
        let zone = self.genesis.zone.is_some();
        *secret(k, FIRST + u32::from(zone) * ZONE_CHAIN_NUMBERS, first).public()
    }
    /// Six-hour steps until what was asked for by now may leave.
    pub fn until_released(&mut self) {
        let epoch = self.ledger.epoch() + UNBONDING_EPOCHS;
        let ms = self.ledger.time_ms() + unbonding_ms(self.genesis.epoch_ms);
        while self.ledger.epoch() < epoch || self.ledger.time_ms() < ms {
            self.block(DAY_MS / 4, &[]);
        }
    }
    pub fn seated(&self, k: &KeyPair) -> bool {
        let set = self.ledger.validators_at(self.ledger.height() + 1).unwrap();
        set.get(&k.commit()).is_some()
    }
    /// Heartbeats until every registered leader chain has begun: up to a
    /// hundred blocks, which would be months at a block a day.
    pub fn until_chains_begin(&mut self) {
        let all = self.ledger.validator_info();
        let last = all.iter().map(|v| v.chain.first_height).max().unwrap();
        while self.ledger.height() < last {
            self.beat();
        }
    }
    /// Heartbeats until this validator votes.
    pub fn until_seated(&mut self, k: &KeyPair) {
        while !self.seated(k) {
            self.beat();
        }
    }
    /// Apply one block with exactly these transactions; panics if any is
    /// refused.
    pub fn block(&mut self, gap_ms: u64, txs: &[Tx]) -> Receipt {
        let (b, refused) = self.build(gap_ms, txs);
        assert!(refused.is_empty(), "refused: {refused:?}");
        self.push(b.expect("a block"))
    }
    pub fn push(&mut self, b: Block) -> Receipt {
        let c = self.commit_for(&b);
        let r = self.try_block(&b).unwrap();
        self.ledger.audit().unwrap();
        self.blocks.push((b, c));
        self.last_receipt = Some(r.clone());
        r
    }
    /// One heartbeat block.
    pub fn beat(&mut self) -> Receipt {
        self.block(HEARTBEAT_MS, &[])
    }
    /// Heartbeats until the epoch number reaches `e`.
    pub fn until_epoch(&mut self, e: u64) {
        while self.ledger.epoch() < e {
            self.beat();
        }
    }
    pub fn why(&self, tx: &Tx) -> Error {
        self.ledger.check_tx(tx).expect_err("must be refused")
    }

    // ---- transactions ----
    pub fn faucet(&self, to: &KeyPair, a: Amount) -> Tx {
        let nonce = self.ledger.faucet_count(&to.commit());
        self.faucet_n(to, a, nonce)
    }
    pub fn faucet_n(&self, to: &KeyPair, amount: Amount, nonce: u64) -> Tx {
        self.signed(
            Payload::Faucet {
                to: to.commit(),
                amount,
                nonce,
            },
            vec![],
            vec![],
            0,
            &[to],
        )
    }
    pub fn signed(
        &self,
        p: Payload,
        inputs: Vec<NoteId>,
        outputs: Vec<(OwnerCommit, u64)>,
        fee: u64,
        by: &[&KeyPair],
    ) -> Tx {
        // Nobody signs evidence, so it has no end.
        let end = match p {
            Payload::Evidence(_) => 0,
            _ => self.ledger.time_ms() + LIFE,
        };
        let mut tx = Tx::new(
            self.net(),
            p,
            inputs
                .into_iter()
                .map(|note| TxIn {
                    note,
                    unlock: Unlock::Key,
                })
                .collect(),
            outputs
                .into_iter()
                .map(|(owner, v)| TxOut {
                    value: amt(v),
                    owner,
                    lock: None,
                })
                .collect(),
            amt(fee),
            end,
        );
        for k in by {
            tx.sign(k).unwrap();
        }
        tx
    }
    /// Any kind, funded from all notes of `from`, change back to it.
    pub fn act(
        &self,
        from: &KeyPair,
        p: Payload,
        pay: &[(OwnerCommit, u64)],
        also: &[&KeyPair],
    ) -> Tx {
        let notes: Vec<Note> = self
            .ledger
            .notes_of(&from.commit())
            .into_iter()
            .filter(|n| n.lock.is_none())
            .take(MAX_TX_INPUTS)
            .collect();
        let total: u64 = notes.iter().map(|n| n.value.micro()).sum();
        let out: u64 = pay.iter().map(|p| p.1).sum();
        let plain = note_bytes(&None);
        let left = plain * (pay.len() as u64 + 1);
        let fee = state_fee(left, plain * notes.len() as u64);
        let change = total
            .saturating_sub(out)
            .saturating_sub(p.absorbs().micro())
            .saturating_sub(fee);
        let mut outputs = pay.to_vec();
        if change > 0 {
            outputs.push((from.commit(), change));
        }
        let mut by = vec![from];
        by.extend_from_slice(also);
        self.signed(
            p,
            notes.iter().map(|n| n.id).collect(),
            outputs,
            fee,
            &by,
        )
    }
    pub fn pay(&self, from: &KeyPair, to: &KeyPair, micro: u64) -> Tx {
        self.act(from, Payload::Transfer, &[(to.commit(), micro)], &[])
    }
    pub fn bond(&self, owner: &KeyPair, validator: &KeyPair, amount: Amount) -> Tx {
        let p = Payload::Bond {
            validator: validator.commit(),
            owner: owner.commit(),
            amount,
            chain: self.chain_for(validator),
        };
        self.act(owner, p, &[], &[validator])
    }
    /// Give a wallet `n` hundreds of test BHRAM (at most 10).
    pub fn fund(&mut self, w: &KeyPair, hundreds: u64) {
        for _ in 0..hundreds {
            let tx = self.faucet(w, bhram(100));
            self.block(MIN_BLOCK_MS, &[tx]);
        }
    }
    pub fn balance(&self, w: &KeyPair) -> u64 {
        self.ledger
            .notes_of(&w.commit())
            .iter()
            .map(|n| n.value.micro())
            .sum()
    }
    pub fn vote(
        &self,
        k: &KeyPair,
        kind: VoteKind,
        height: u64,
        round: u32,
        block: Option<[u8; 32]>,
    ) -> Vote {
        Vote::sign(
            k,
            &self.net(),
            kind,
            height,
            round,
            block.map(BlockHash),
            None,
        )
        .unwrap()
    }
    pub fn evidence(&self, a: Vote, b: Vote) -> Tx {
        self.signed(Payload::Evidence(Box::new((a, b))), vec![], vec![], 0, &[])
    }
    pub fn double(&self, k: &KeyPair, height: u64) -> Tx {
        self.evidence(
            self.vote(k, VoteKind::Prevote, height, 0, Some([1; 32])),
            self.vote(k, VoteKind::Prevote, height, 0, Some([2; 32])),
        )
    }
    /// A closed epoch in pieces, cut again from the stored blocks.
    pub fn columns(&self, lane: Lane, e: &EpochRecord) -> EpochColumns {
        let first = e.first_height as usize - 1;
        let before = first.checked_sub(1).map(|i| self.blocks[i].0.header.clone());
        let blocks = &self.blocks[first..first + e.blocks as usize];
        EpochColumns::build(lane, before, blocks.iter().map(|b| &b.0), |tx| {
            self.ledger.keeps_proof(tx)
        })
    }
    /// Let `by` answer for this stake of `owner`.
    pub fn bind(&mut self, owner: &KeyPair, stake: Hash32, by: &KeyPair) {
        let key = by.commit();
        let tx = self.act(owner, Payload::DutyKey { stake, key }, &[], &[]);
        self.block(MIN_BLOCK_MS, &[tx]);
    }
    /// Answer this epoch's duty challenge from the stored blocks.
    pub fn duty(&self, by: &KeyPair, stake: Hash32) -> Option<Tx> {
        self.duty_claiming(by, stake, |task, item| {
            let ModuleProof::Raw(proof) = &item.proof else {
                return None;
            };
            let t = self.ledger.trace(item, &task.key(), &task.plant(proof))?;
            Some(task.claim(&t))
        })
    }
    /// The proofs of a closed epoch that members check again.
    pub fn check_items(&self, e: &EpochRecord) -> Vec<CheckItem> {
        let first = e.first_height as usize - 1;
        let blocks = &self.blocks[first..first + e.blocks as usize];
        let txs = blocks.iter().flat_map(|b| &b.0.txs);
        txs.filter_map(|tx| self.ledger.check_item(tx)).collect()
    }
    /// The same with a claim of the caller's making.
    pub fn duty_claiming(
        &self,
        by: &KeyPair,
        stake: Hash32,
        claim: impl Fn(&CheckTask, &CheckItem) -> Option<Hash32>,
    ) -> Option<Tx> {
        let c = self.ledger.challenge(&stake)?;
        let claim = match &c.check {
            None => None,
            Some(t) => Some(claim(t, &self.check_items(&t.record)[t.at as usize])?),
        };
        let answer = c.answer(|q| {
            let columns = self.columns(q.lane, &q.record);
            let (column, beside) = columns.column(q.column)?;
            bhram_ledger::pieces::CellProof::build(column, &beside, q.cell).ok()
        }, claim)?;
        let p = Payload::DutyAnswer {
            stake,
            epoch: self.ledger.epoch(),
            answer,
        };
        Some(self.signed(p, vec![], vec![], 0, &[by]))
    }
}
