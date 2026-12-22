//! A small chain driven by hand: real keys, real signatures, real blocks.
#![allow(dead_code)]
use bhram_core::*;
use bhram_ledger::params::*;
use bhram_ledger::*;
use std::sync::Arc;

pub const T0: u64 = 1_800_000_000_000;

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
    Arc::new(KeyPair::from_seed(&s).unwrap())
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
                    lottery_key: signers[i as usize].lottery_key(),
                    owner: key(2, i).commit(),
                })
                .collect(),
            modules: vec![],
            zone: None,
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
                self.lottery(&p),
                self.blocks.last().map(|b| b.1.clone()),
                txs,
            )
            .unwrap()
    }
    pub fn lottery(&self, leader: &OwnerCommit) -> LotteryProof {
        let k = self.signers.iter().find(|k| k.commit() == *leader);
        k.expect("the leader's key")
            .lottery_prove(&self.ledger.lottery_message())
            .unwrap()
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
        let r = self.ledger.apply_block(&b).unwrap();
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
            0,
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
        let change = total
            .saturating_sub(out)
            .saturating_sub(p.absorbs().micro())
            .saturating_sub(MIN_FEE_MICRO);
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
            MIN_FEE_MICRO,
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
            lottery_key: validator.lottery_key(),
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
    /// Answer this epoch's duty challenge from the stored blocks.
    pub fn duty(&self, owner: &KeyPair, stake: Hash32) -> Option<Tx> {
        let c = self.ledger.challenge(&stake)?;
        let at = |h: u64| &self.blocks[h as usize - 1].0;
        let bodies: Vec<Hash32> = (c.record.first_height..c.record.first_height + c.record.blocks)
            .map(|h| at(h).header.body)
            .collect();
        let b = at(c.height);
        let answer = c.answer(&Block::body_bytes(&b.last_commit, &b.txs), &bodies)?;
        let p = Payload::DutyAnswer {
            stake,
            epoch: self.ledger.epoch(),
            answer,
        };
        Some(self.act(owner, p, &[], &[]))
    }
}
