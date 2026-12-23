//! Answers for the JSON API, from the store and the present state.
use crate::app::{Detail, Source};
use crate::modules;
use crate::route::Out;
use crate::shared::{Shared, Taken, Trouble};
use crate::warnings;
use bhram_core::params::{HEARTBEAT_MS, MIN_FEE_MICRO};
use bhram_core::*;
use bhram_ledger::{Ledger, ModuleId, PayoutReason};
use bhram_private::second::Accepted;
use bhram_rpc::*;
use bhram_rpc::{ModuleProof, Recovery};
use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Most ids in one answer about an offline account.
const MAX_DEVICES: usize = 100;
const MAX_LOTS: usize = 1_000;

/// The second part says how a payment leaves this node. Visitors get the
/// normal way: sending theirs on by Tor could go in a circle.
pub struct NodeApi(pub Arc<Shared>, pub Option<Arc<Out>>);

fn broken(e: impl std::fmt::Display) -> ApiError {
    tracing::error!(error = %e, "answering a question failed");
    ApiError::Internal
}
fn address(s: &str) -> ApiResult<Address> {
    Address::from_str(s).map_err(|e| ApiError::Bad(format!("not a BHRAM address: {e}")))
}
fn addr(c: &OwnerCommit) -> String {
    Address(*c).to_string()
}
fn micro(a: Amount) -> Micro {
    Micro(a.micro())
}
fn note(n: &bhram_core::Note) -> bhram_rpc::Note {
    bhram_rpc::Note {
        id: n.id.to_string(),
        owner: addr(&n.owner),
        value: micro(n.value),
        lock: n.lock.as_ref().map(|l| bhram_rpc::Lock {
            kind: match l {
                bhram_core::Lock::Timelock { .. } => "timelock",
                bhram_core::Lock::Hashlock { .. } => "hashlock",
                bhram_core::Lock::MultiKey { .. } => "multi_key",
                bhram_core::Lock::Allowance(_) => "allowance",
            }
            .into(),
            raw: hex::encode(l.to_bytes()),
        }),
    }
}
fn kind(k: TxKind) -> String {
    match k {
        TxKind::Transfer => "transfer",
        TxKind::Bond => "bond",
        TxKind::Unbond => "unbond",
        TxKind::Withdraw => "withdraw",
        TxKind::RotateKey => "rotate_key",
        TxKind::Evidence => "evidence",
        TxKind::DutyAnswer => "duty_answer",
        TxKind::Stake => "stake",
        TxKind::Unstake => "unstake",
        TxKind::Recover => "recover",
        TxKind::CancelRecovery => "cancel_recovery",
        TxKind::RegisterChain => "register_chain",
        TxKind::CanaryClaim => "canary_claim",
        TxKind::EmergencyVote => "emergency_vote",
        TxKind::BackupTransfer => "backup_transfer",
        TxKind::ChainCatchUp => "chain_catch_up",
        // Of a module: the pool, offline cash, zones, programs.
        TxKind::Module(n) => return format!("module_{n}"),
        #[allow(unreachable_patterns)]
        _ => "faucet",
    }
    .into()
}
fn sum<'a>(notes: impl Iterator<Item = &'a bhram_core::Note>) -> Micro {
    Micro(notes.fold(0u64, |t, n| t.saturating_add(n.value.micro())))
}
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| u64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

impl NodeApi {
    fn block_at(&self, h: u64) -> ApiResult<(bhram_core::Block, bhram_store::StoredBlock)> {
        let b = self
            .0
            .store
            .block(h)
            .map_err(broken)?
            .ok_or(ApiError::NotFound("block"))?;
        Ok((bhram_core::Block::from_bytes(&b.block).map_err(broken)?, b))
    }
    fn detail(&self, h: u64, i: u32) -> ApiResult<Detail> {
        self.0
            .store
            .item(h, i)
            .map_err(broken)?
            .and_then(|b| Detail::read(&b))
            .ok_or(ApiError::Internal)
    }
    fn waiting(&self, tx: &bhram_core::Tx, l: &Ledger, state: TxState, reason: Option<String>) -> bhram_rpc::Tx {
        let inputs = tx.inputs.iter().filter_map(|i| l.note(&i.note));
        bhram_rpc::Tx {
            hash: tx.hash().to_string(),
            state,
            reason,
            kind: kind(tx.kind()),
            fee: micro(tx.fee),
            inputs: inputs.map(|n| note(&n)).collect(),
            outputs: tx.output_notes().iter().map(note).collect(),
            height: None,
            time_ms: None,
            raw: hex::encode(tx.to_bytes()),
        }
    }
    fn health(&self, l: &Ledger) -> (Health, String) {
        let s = &self.0;
        match s.trouble() {
            Some(Trouble::DiskFull) => {
                return (
                    Health::DiskFull,
                    "The disk is full. Free some space; the node then continues by itself.".into(),
                )
            }
            Some(Trouble::Failed(why)) => {
                return (Health::Failed, format!("This node stopped taking part: {why}"))
            }
            None => {}
        }
        let peers = s.net().map(|n| n.peers()).unwrap_or_default();
        let ahead = peers.iter().filter(|p| p.status.height > l.height().saturating_add(2));
        // One peer's claim is not enough to call ourselves behind.
        if ahead.count().saturating_mul(2) > peers.len() {
            return (Health::Syncing, "Fetching blocks from other nodes.".into());
        }
        let alone_is_enough = s.voter.is_some_and(|v| {
            l.validators_at(l.height().saturating_add(1))
                .and_then(|set| set.get(&v).map(|m| m.weight >= set.quorum()))
                .unwrap_or(false)
        });
        if peers.is_empty() && !alone_is_enough {
            return (
                Health::Alone,
                "No other node found yet. Check the internet connection and the seed list.".into(),
            );
        }
        let quiet_ms = now_ms().saturating_sub(l.time_ms().max(s.genesis.time_ms));
        if quiet_ms > HEARTBEAT_MS.saturating_mul(2) {
            return (
                Health::Stalled,
                "No new block for a while: too few validators are taking part. Payments wait."
                    .into(),
            );
        }
        (Health::Ok, "Up to date.".into())
    }
}

fn not_kept() -> ApiError {
    ApiError::Unavailable("this node does not keep the coins of that zone".into())
}
impl NodeApi {
    fn owner_only(&self) -> ApiResult<()> {
        if self.1.is_some() && self.0.feed.on() {
            return Ok(());
        }
        Err(ApiError::Bad("only the owner of this node may ask for that".into()))
    }
    fn zone_view(&self, l: &Ledger, id: &Hash32, z: &bhram_zones::Zone) -> ApiResult<bhram_rpc::Zone> {
        let s = bhram_zones::look(l, now_ms(), |v| bhram_zones::MainSide::status(v, id));
        let s = s.and_then(|s| s).map_err(broken)?;
        Ok(bhram_rpc::Zone {
            id: id.to_string(),
            reserve: Micro(s.reserve),
            steps: s.steps,
            opened: z.opened,
            waiting: s.waiting,
            witnesses: u32::try_from(s.witnesses).unwrap_or(u32::MAX),
            open_to_all: s.open_to_all,
            turn: s.turn.map(|t| addr(&t)),
            kept: self.0.zones.kept(id),
        })
    }
}

impl Api for NodeApi {
    fn status(&self) -> ApiResult<Status> {
        let s = &self.0;
        let l = s.ledger();
        let (health, message) = self.health(&l);
        let peers = s.net().map(|n| n.peers()).unwrap_or_default();
        let validator = s.voter.map(|v| {
            let set = l.validators_at(l.height().saturating_add(1));
            let active = set.is_some_and(|set| set.get(&v).is_some());
            let voting = s.voting.lock().unwrap_or_else(|p| p.into_inner()).clone();
            let silent_because = if !active {
                Some("This validator is not in the voting set; bond coins to join.".into())
            } else if voting.asking_peers {
                Some("Asking other validators what they last saw, so as never to vote twice.".into())
            } else if !voting.may_sign(l.height().saturating_add(1)) {
                Some(format!(
                    "Listening until the others have moved past everything it may have \
                     voted on (block {}).",
                    voting.mute.0
                ))
            } else {
                None
            };
            OwnValidator {
                key: v.to_string(),
                active,
                silent_because,
                lock_vote: own_vote(&l, &v),
                need: own_need(&l, &v),
            }
        });
        Ok(Status {
            network: NETWORK_ID.into(),
            genesis: s.genesis.hash().to_string(),
            version: env!("CARGO_PKG_VERSION").into(),
            health,
            message,
            height: l.height(),
            block: l.tip().to_string(),
            block_time_ms: l.time_ms(),
            state_root: l.state_root().to_string(),
            epoch: l.epoch(),
            peers: u32::try_from(peers.len()).unwrap_or(u32::MAX),
            claimed_height: peers.iter().map(|p| p.status.height).max().unwrap_or(0),
            first_block: s.store.first_height().map_err(broken)?.unwrap_or(1),
            pending_txs: u32::try_from(s.pool().len()).unwrap_or(u32::MAX),
            validator,
            private_pool_stopped: modules::pool_stop(&l).map(|s| PoolStop {
                height: s.height,
                dispute: s.dispute.to_string(),
                accepted: match s.accepted {
                    Accepted::First => Checker::First,
                    Accepted::Second => Checker::Second,
                },
            }),
            lock_notice: warnings::lock(&l),
        })
    }

    fn genesis(&self) -> ApiResult<Genesis> {
        let g = &self.0.genesis;
        Ok(Genesis {
            network: NETWORK_ID.into(),
            hash: g.hash().to_string(),
            time_ms: g.time_ms,
            epoch_ms: g.epoch_ms,
            validators: g
                .validators
                .iter()
                .map(|v| GenesisValidator {
                    key: v.keys.commit().to_string(),
                    owner: addr(&v.owner),
                })
                .collect(),
            raw: hex::encode(g.to_bytes()),
        })
    }

    fn block(&self, height: u64) -> ApiResult<bhram_rpc::Block> {
        let (b, stored) = self.block_at(height)?;
        let c = stored.commit.as_ref().map(|c| Commit::from_bytes(c)).transpose().map_err(broken)?;
        Ok(bhram_rpc::Block {
            height,
            hash: b.hash().to_string(),
            parent: b.header.parent.to_string(),
            time_ms: b.header.time_ms,
            proposer: b.header.proposer.to_string(),
            state_root: b.header.state_root.to_string(),
            txs: b
                .txs
                .iter()
                .map(|t| TxSummary {
                    hash: t.hash().to_string(),
                    kind: kind(t.kind()),
                    fee: micro(t.fee),
                    amount_out: sum(t.output_notes().iter()),
                })
                .collect(),
            signers: c.iter().flat_map(|c| &c.sigs).map(|s| s.validator.to_string()).collect(),
            round: c.as_ref().map_or(0, |c| c.round),
            raw: hex::encode(&stored.block),
            commit: stored.commit.map(hex::encode),
        })
    }

    fn tx(&self, hash: [u8; 32]) -> ApiResult<bhram_rpc::Tx> {
        let s = &self.0;
        if let Some((h, i)) = s.store.find_tx(&hash).map_err(broken)? {
            let (b, _) = self.block_at(h).map_err(|e| match e {
                ApiError::NotFound(_) => ApiError::Unavailable(format!(
                    "this payment is final in block {h}, which this node no longer keeps"
                )),
                e => e,
            })?;
            let tx = usize::try_from(i)
                .ok()
                .and_then(|i| b.txs.get(i))
                .ok_or(ApiError::Internal)?;
            let d = self.detail(h, i)?;
            return Ok(bhram_rpc::Tx {
                hash: tx.hash().to_string(),
                state: TxState::Final,
                reason: None,
                kind: kind(tx.kind()),
                fee: micro(tx.fee),
                inputs: d.spent.iter().map(note).collect(),
                outputs: d.created.iter().map(note).collect(),
                height: Some(h),
                time_ms: Some(b.header.time_ms),
                raw: hex::encode(tx.to_bytes()),
            });
        }
        let id = TxHash(hash);
        let waiting = s.pool().get(&id).cloned();
        if let Some(e) = waiting {
            return Ok(self.waiting(&e.tx, &s.ledger(), TxState::Pending, None));
        }
        if let Some(why) = s.refusal(&id) {
            return Ok(bhram_rpc::Tx {
                hash: id.to_string(),
                state: TxState::Refused,
                reason: Some(why),
                kind: String::new(),
                fee: Micro(0),
                inputs: vec![],
                outputs: vec![],
                height: None,
                time_ms: None,
                raw: String::new(),
            });
        }
        Err(ApiError::NotFound("transaction"))
    }

    fn notes(&self, address_: &str, after: Option<[u8; 32]>, limit: usize) -> ApiResult<Notes> {
        let a = address(address_)?;
        let l = self.0.ledger();
        let ids = self
            .0
            .store
            .owned(&a.0 .0, after, limit.saturating_add(1))
            .map_err(broken)?;
        let more = ids.len() > limit;
        let page = ids.get(..limit.min(ids.len())).unwrap_or(&[]);
        Ok(Notes {
            address: a.to_string(),
            height: l.height(),
            next: page
                .last()
                .filter(|_| more)
                .map(|n| NoteId(*n).to_string()),
            // A note spent between the two reads is simply left out.
            notes: page
                .iter()
                .filter_map(|id| l.note(&NoteId(*id)))
                .map(|n| note(&n))
                .collect(),
        })
    }

    fn history(
        &self,
        address_: &str,
        before: Option<(u64, u32)>,
        limit: usize,
    ) -> ApiResult<History> {
        let a = address(address_)?;
        let rows = self
            .0
            .store
            .history(&a.0 .0, before, limit)
            .map_err(broken)?;
        let next = (rows.len() == limit)
            .then(|| rows.last().map(|r| format!("{}-{}", r.height, r.index)))
            .flatten();
        let mut items = Vec::new();
        for r in rows {
            let d = self.detail(r.height, r.index)?;
            let time_ms = match self.block_at(r.height) {
                Ok((b, _)) => b.header.time_ms,
                Err(ApiError::NotFound(_)) => 0,
                Err(e) => return Err(e),
            };
            let mine = |n: &&bhram_core::Note| n.owner == a.0;
            items.push(HistoryItem {
                kind: match d.source {
                    Source::Tx => HistoryKind::Tx,
                    Source::Reward(PayoutReason::Votes) => HistoryKind::VoteReward,
                    Source::Reward(PayoutReason::Duty) => HistoryKind::DutyReward,
                    Source::Module => HistoryKind::ModulePayout,
                },
                id: Hash32(r.id).to_string(),
                height: r.height,
                time_ms,
                received: sum(d.created.iter().filter(mine)),
                spent: sum(d.spent.iter().filter(mine)),
            });
        }
        Ok(History {
            address: a.to_string(),
            height: self.0.ledger().height(),
            items,
            next,
        })
    }

    fn validators(&self, height: Option<u64>) -> ApiResult<Validators> {
        let l = self.0.ledger();
        let next = l.height().saturating_add(1);
        let height = height.unwrap_or(next);
        let set = match l.validators_at(height) {
            Some(s) => s,
            None if height == 0 || height > next => return Err(ApiError::NotFound("height")),
            // The sets are only in the state. Rebuilding an old state
            // would cost minutes, so say so instead.
            None => {
                return self
                    .0
                    .set_at(height)
                    .map_err(broken)?
                    .map(|set| sets(height, &set, None))
                    .ok_or(ApiError::NotFound("validator set for that height"))
            }
        };
        Ok(sets(height, &set, (height == next).then_some(&l)))
    }

    fn positions(&self, address_: &str) -> ApiResult<Positions> {
        let a = address(address_)?;
        let s = &self.0;
        let l = s.ledger();
        let ends = l.epoch_ends_ms();
        // The release opens with the first block of the ready epoch.
        let when = |ready: u64| {
            let more = ready.saturating_sub(l.epoch().saturating_add(1));
            ends.saturating_add(more.saturating_mul(s.genesis.epoch_ms))
        };
        let mut positions = Vec::new();
        for st in l.stake_info().into_iter().filter(|x| x.owner == a.0) {
            let duty = l.challenge(&st.id).map(|c| Duty {
                epoch: c.epoch,
                done: st.answered,
                answer: (!st.answered)
                    .then(|| self.duty_answer(&c))
                    .flatten()
                    .map(hex::encode),
            });
            positions.push(Position {
                kind: if st.ready.is_some() {
                    PositionKind::Unbonding
                } else {
                    PositionKind::Stake
                },
                id: st.id.to_string(),
                amount: Micro(st.amount),
                ready_epoch: st.ready.map(|r| r.0),
                ready_ms: st.ready.map(|(epoch, ms)| when(epoch).max(ms)),
                duty,
                chain: None,
            });
        }
        for v in l.validator_info().into_iter().filter(|v| v.owner == a.0) {
            if v.bond > 0 {
                positions.push(Position {
                    kind: PositionKind::Bond,
                    id: v.id.to_string(),
                    amount: Micro(v.bond),
                    ready_epoch: None,
                    ready_ms: None,
                    duty: None,
                    chain: Some(BondChain {
                        number: v.chain.number,
                        first_height: v.chain.first_height,
                    }),
                });
            }
            for r in v.unbonding {
                positions.push(Position {
                    kind: PositionKind::Unbonding,
                    id: r.id.to_string(),
                    amount: Micro(r.amount),
                    ready_epoch: Some(r.ready_epoch),
                    ready_ms: Some(when(r.ready_epoch).max(r.ready_ms)),
                    duty: None,
                    chain: None,
                });
            }
        }
        Ok(Positions {
            address: a.to_string(),
            height: l.height(),
            positions,
            faucet_turns: l.faucet_count(&a.0),
        })
    }

    fn note_proof(&self, id: [u8; 32]) -> ApiResult<NoteProof> {
        let l = self.0.ledger();
        let p = l
            .prove_note(&NoteId(id))
            .ok_or(ApiError::NotFound("unspent note"))?;
        Ok(NoteProof {
            id: NoteId(id).to_string(),
            height: l.height(),
            state_root: l.state_root().to_string(),
            raw: hex::encode(p.to_bytes()),
        })
    }

    fn block_proof(&self, height: u64) -> ApiResult<BlockProof> {
        let l = self.0.ledger();
        let e = l
            .epoch_of(height)
            .ok_or(ApiError::NotFound("block of a finished epoch"))?;
        let hashes = self.0.store.hashes(e.first_height, e.blocks).map_err(broken)?;
        let hashes: Vec<_> = hashes.into_iter().map(BlockHash).collect();
        let p = l
            .prove_block(height, &hashes)
            .ok_or_else(|| broken("stored block hashes do not give the epoch's root"))?;
        Ok(BlockProof {
            height: l.height(),
            raw: hex::encode(p.to_bytes()),
        })
    }

    fn module_proof(&self, id: u8, key: [u8; 32]) -> ApiResult<ModuleProof> {
        let l = self.0.ledger();
        let p = modules::record_proof(&l, id, key).ok_or(ApiError::NotFound("record"))?;
        Ok(ModuleProof {
            height: l.height(),
            raw: hex::encode(p.to_bytes()),
        })
    }

    fn offline_account(&self, address_: &str) -> ApiResult<OfflineAccount> {
        let owner = address(address_)?.commit().0;
        let s = &self.0.store;
        let rows = |prefix: Vec<u8>, max: usize| s.index_last(&prefix, max.saturating_add(1)).map_err(broken);
        let devices = rows(modules::device_prefix(&owner), MAX_DEVICES)?;
        let lots = rows(modules::lot_prefix(&owner), MAX_LOTS)?;
        Ok(OfflineAccount {
            account: hex::encode(owner),
            more: devices.len() > MAX_DEVICES || lots.len() > MAX_LOTS,
            devices: devices.iter().take(MAX_DEVICES).map(|(k, _)| hex::encode(k)).collect(),
            lots: lots.iter().take(MAX_LOTS).map(|(_, v)| hex::encode(v)).collect(),
        })
    }

    fn offline_flags(&self, after: Option<[u8; 32]>, limit: usize) -> ApiResult<OfflineFlags> {
        let mut rows = self
            .0
            .store
            .index_after(modules::FLAG_PREFIX, after.as_ref().map(|a| a.as_slice()), limit.saturating_add(1))
            .map_err(broken)?;
        let more = rows.len() > limit;
        rows.truncate(limit);
        let next = if more { rows.last().map(|(k, _)| hex::encode(k)) } else { None };
        let flags = rows
            .iter()
            .map(|(k, v)| {
                let who = <[u8; 32]>::try_from(v.as_slice())
                    .map_err(|_| broken("a damaged flag in the index"))?;
                Ok(OfflineFlag {
                    key: hex::encode(k),
                    who: addr(&OwnerCommit(who)),
                })
            })
            .collect::<ApiResult<_>>()?;
        Ok(OfflineFlags { flags, next })
    }

    fn contracts_of(&self, address_: &str, after: Option<[u8; 32]>, limit: usize) -> ApiResult<Contracts> {
        let prefix = modules::party_prefix(&address(address_)?.commit().0);
        let l = self.0.ledger();
        let open = l.module_store(ModuleId::Programs).ok_or(ApiError::NotFound("contracts"))?;
        let rows = self.0.store
            .index_after(&prefix, after.as_ref().map(|a| a.as_slice()), limit)
            .map_err(broken)?;
        let ids = rows
            .iter()
            .map(|(k, _)| k.as_slice().try_into().map(Hash32).map_err(|_| broken("a damaged contract in the index")))
            .collect::<ApiResult<Vec<Hash32>>>()?;
        Ok(Contracts {
            next: ids.last().filter(|_| ids.len() == limit).map(Hash32::to_string),
            contracts: ids.iter().filter(|i| open.contains(i)).map(Hash32::to_string).collect(),
        })
    }

    fn asset_notes(&self, address_: &str, after: Option<[u8; 32]>, limit: usize) -> ApiResult<AssetNotes> {
        let owner = address(address_)?.commit();
        let l = self.0.ledger();
        let store = l.module_store(ModuleId::Programs).ok_or(ApiError::NotFound("contracts"))?;
        let mut rows: Vec<_> = bhram_programs::notes_after(store, &owner, after.map(Hash32))
            .take(limit.saturating_add(1))
            .collect();
        let more = rows.len() > limit;
        rows.truncate(limit);
        Ok(AssetNotes {
            next: rows.last().filter(|_| more).map(|(id, _)| id.to_string()),
            notes: rows
                .iter()
                .map(|(id, n)| AssetNote {
                    id: id.to_string(),
                    asset: n.asset.to_string(),
                    units: n.units.to_string(),
                })
                .collect(),
        })
    }

    fn zones(&self) -> ApiResult<bhram_rpc::Zones> {
        let l = self.0.ledger();
        let store = l.module_store(ModuleId::Zones).ok_or(ApiError::NotFound("zones"))?;
        let all = bhram_zones::MainSide::zones(store).map_err(broken)?;
        let zones = all.iter().map(|(id, z)| self.zone_view(&l, id, z)).collect::<ApiResult<_>>()?;
        Ok(bhram_rpc::Zones { zones })
    }
    fn zone_keep(&self, zone: [u8; 32]) -> ApiResult<bhram_rpc::Zone> {
        self.owner_only()?;
        let id = Hash32(zone);
        self.0.zones.keep(&self.0, id).map_err(ApiError::Unavailable)?;
        let l = self.0.ledger();
        let store = l.module_store(ModuleId::Zones).ok_or(ApiError::NotFound("zones"))?;
        let z = bhram_zones::MainSide::zone(store, &id).map_err(|_| ApiError::NotFound("zone"))?;
        self.zone_view(&l, &id, &z)
    }
    fn zone_open(&self, zone: [u8; 32], address_: &str, ids: &[[u8; 32]]) -> ApiResult<bhram_rpc::ZoneNotes> {
        let owner = address(address_)?.commit();
        let part = |b: &bhram_zones::Book| {
            let mine = b.notes_of(&owner).into_iter().map(|n| n.id);
            let keys = mine.chain(ids.iter().map(|i| NoteId(*i))).collect();
            (b.tree().root(), hex::encode(b.tree().opened(&keys).to_bytes()))
        };
        let (root, tree) = self.0.zones.with_book(&Hash32(zone), part).ok_or_else(not_kept)?;
        Ok(bhram_rpc::ZoneNotes { zone: hex::encode(zone), root: root.to_string(), tree })
    }
    fn zone_tx(&self, hash: [u8; 32]) -> ApiResult<bhram_rpc::ZoneTx> {
        let found = crate::zones::found(&self.0.store, &hash).map_err(broken)?;
        let (state, height) = match found {
            Some((true, h)) => ("final", Some(h)),
            Some((false, h)) => ("refused", Some(h)),
            None if self.0.zones.waits(&TxHash(hash)) => ("waiting", None),
            None => ("unknown", None),
        };
        let time_ms = height.map(|h| self.block_at(h).map(|(b, _)| b.header.time_ms)).transpose()?.unwrap_or(0);
        Ok(bhram_rpc::ZoneTx { state: state.into(), height, time_ms })
    }
    fn zone_pay(&self, zone: [u8; 32], raw: Vec<u8>) -> ApiResult<bhram_rpc::ZoneTx> {
        let tx = bhram_core::Tx::from_bytes(&raw).map_err(|e| ApiError::Bad(e.to_string()))?;
        let id = tx.hash();
        let known = self.zone_tx(id.0)?;
        if known.height.is_some() {
            return Ok(known);
        }
        let main = self.0.ledger().genesis_hash();
        let wrap = |b: &bhram_zones::Book| bhram_zones::Offer::of(b, tx).wrap(&main).to_bytes();
        let raw = self.0.zones.with_book(&Hash32(zone), wrap).ok_or_else(not_kept)?;
        // From here on like any payment, by Tor or Nym if that is chosen.
        let sent = self.submit(raw)?;
        if sent.state == TxState::Refused {
            return Err(ApiError::Bad(sent.reason.unwrap_or_default()));
        }
        self.zone_tx(id.0)
    }
    fn zone_step(&self, zone: [u8; 32], ask: bhram_rpc::ZoneAuthor) -> ApiResult<bhram_rpc::ZoneStep> {
        self.owner_only()?;
        let (author, payee) = (address(&ask.author)?.commit(), address(&ask.payee)?.commit());
        let made = self.0.zones.step(&self.0, &Hash32(zone), author, payee);
        let tx = made.map_err(ApiError::Unavailable)?.ok_or(ApiError::NotFound("step to make in this zone"))?;
        Ok(bhram_rpc::ZoneStep { raw: hex::encode(tx.to_bytes()) })
    }

    fn preview_work(&self, raw: &[u8]) -> ApiResult<u32> {
        let bad = |e: &dyn std::fmt::Display| ApiError::Bad(e.to_string());
        let tx = bhram_core::Tx::from_bytes(raw).map_err(|e| bad(&e))?;
        let Payload::Module { kind: bhram_programs::RUN, body } = &tx.payload else {
            return Err(ApiError::Bad("not a contract call".into()));
        };
        let run = bhram_programs::Run::from_bytes(body).map_err(|e| bad(&e))?;
        let l = self.0.ledger();
        let store = l.module_store(ModuleId::Programs).ok_or(ApiError::NotFound("contracts"))?;
        let units = bhram_programs::price(store, &run).map_err(|e| bad(&e))?.units;
        // Above the limit it is refused before it runs.
        Ok(if units > bhram_programs::MAX_UNITS_PER_TX { 1 } else { units.max(1) })
    }

    fn preview(&self, raw: Vec<u8>, signers: Vec<String>) -> ApiResult<Tried> {
        let tx = bhram_core::Tx::from_bytes(&raw).map_err(|e| ApiError::Bad(e.to_string()))?;
        let signers = signers.iter().map(|s| Ok(address(s)?.commit())).collect::<ApiResult<Vec<_>>>()?;
        let p = bhram_programs::preview::preview(&self.0.ledger(), &tx, &signers, now_ms())
            .map_err(|e| ApiError::Bad(e.to_string()))?;
        Ok(Tried {
            fee: Micro(p.price.fee),
            changes: p
                .changes
                .iter()
                .map(|c| AssetChange {
                    account: addr(&c.account),
                    asset: c.asset.to_string(),
                    units: c.units.to_string(),
                })
                .collect(),
        })
    }

    fn private_feed(&self, after: u64, limit: usize) -> ApiResult<PrivateFeed> {
        let s = &self.0.store;
        let prefix = modules::FEED_PREFIX;
        let rows = s
            .index_after(prefix, Some(&after.to_be_bytes()), limit)
            .map_err(broken)?;
        let count = modules::feed_count(s).map_err(broken)?;
        let items = rows
            .iter()
            .map(|(_, v)| {
                let e = modules::FeedEntry::read(v)
                    .ok_or_else(|| broken("a damaged entry in the private feed"))?;
                Ok(PrivatePayment {
                    height: e.height,
                    time_ms: e.time_ms,
                    tx: TxHash(e.tx).to_string(),
                    raw: hex::encode(e.raw),
                })
            })
            .collect::<ApiResult<_>>()?;
        Ok(PrivateFeed { count, items })
    }

    fn recovery(&self, address_: &str) -> ApiResult<Recovery> {
        let a = address(address_)?;
        let l = self.0.ledger();
        let p = l
            .prove_recovery(&a.0)
            .ok_or_else(|| broken("no proof about a recovery"))?;
        let heir = l.heir(&a.0);
        Ok(Recovery {
            address: a.to_string(),
            height: l.height(),
            waiting: l
                .recovery_of(&a.0)
                .filter(|r| r.at_ms > l.time_ms())
                .map(|r| WaitingRecovery {
                    new_owner: addr(&r.new_owner),
                    at_ms: r.at_ms,
                }),
            heir: addr(&heir),
            raw: hex::encode(p.to_bytes()),
        })
    }

    fn supply(&self) -> ApiResult<Supply> {
        let l = self.0.ledger();
        Ok(supply_of(l.height(), &l.supply()))
    }

    fn epoch(&self) -> ApiResult<Epoch> {
        let l = self.0.ledger();
        let stakes = l.stake_info();
        let live = stakes.iter().filter(|s| s.ready.is_none());
        Ok(Epoch {
            height: l.height(),
            epoch: l.epoch(),
            ends_ms: l.epoch_ends_ms(),
            length_ms: self.0.genesis.epoch_ms,
            stakes: u32::try_from(live.clone().count()).unwrap_or(u32::MAX),
            staked: Micro(live.fold(0, |t: u64, s| t.saturating_add(s.amount))),
        })
    }

    fn peers(&self) -> ApiResult<Peers> {
        let Some(net) = self.0.net() else {
            return Err(ApiError::Unavailable("the network is starting".into()));
        };
        let list = net.peers();
        Ok(Peers {
            count: u32::try_from(list.len()).unwrap_or(u32::MAX),
            peers: list
                .iter()
                .map(|p| Peer {
                    id: p.id.to_string(),
                    inbound: p.inbound,
                    address: p.ip.map(|a| a.to_string()),
                    connected_secs: p.connected_secs,
                    height: p.status.height,
                    rtt_ms: p.rtt_ms,
                })
                .collect(),
            me: Some(net.seed().to_string()),
        })
    }

    fn submit(&self, raw: Vec<u8>) -> ApiResult<Submitted> {
        let s = &self.0;
        // Before it can come up in a block.
        if let (true, Ok(tx)) = (s.feed.on(), bhram_core::Tx::from_bytes(&raw)) {
            s.feed.own(tx.hash());
        }
        let (hash, taken) = s.take(&raw, true);
        let Some(hash) = hash else {
            return Err(ApiError::Bad(match taken {
                Taken::Broken(why) => why,
                _ => "not a transaction".into(),
            }));
        };
        let answer = |state, reason, height| Submitted {
            hash: hash.to_string(),
            state,
            reason,
            height,
        };
        Ok(match taken {
            Taken::Pending { new } => {
                // Sent again: the first try may have been lost.
                let quiet = s.pool().get(&hash).is_none_or(|e| e.quiet);
                if let Some(net) = s.net() {
                    if let (true, Some(Out::Private(p))) = (new || quiet, self.1.as_deref()) {
                        p.send(s, hash, &raw);
                    } else if new || quiet {
                        if self.1.as_ref().is_some_and(|o| o.keeps_back(&raw)) {
                            return Err(ApiError::Unavailable(
                                "it was first sent through Tor or Nym and waits for that; sending \
                                 it openly needs your consent"
                                    .into(),
                            ));
                        }
                        if net.submit_tx(&raw).map_err(broken)? {
                            s.feed.handed(hash, 1, true);
                        }
                    } else {
                        let n = net.repeat_tx(&raw).map_err(broken)?;
                        s.feed.handed(hash, n, false);
                    }
                }
                answer(TxState::Pending, None, None)
            }
            Taken::Final { height } => answer(TxState::Final, None, Some(height)),
            Taken::Refused(why) | Taken::Broken(why) => {
                answer(TxState::Refused, Some(why), None)
            }
            Taken::Later(why) => return Err(ApiError::Unavailable(why)),
            Taken::NotYet => {
                return Err(ApiError::Unavailable(
                    "it spends coins from a payment that is still waiting; send it again once \
                     that one is final"
                        .into(),
                ))
            }
            Taken::Full => {
                return Err(ApiError::Unavailable(
                    "too many payments are waiting; raise the fee or try again later".into(),
                ))
            }
        })
    }

    fn events(&self, after: u64) -> ApiResult<Events> {
        self.0.feed.read(after).ok_or(ApiError::NotFound("event feed"))
    }
    fn event_after(&self, after: u64) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        let mut last = self.0.feed.last();
        Box::pin(async move {
            // Closed means the node is stopping: answer at once.
            let _ = last.wait_for(|n| *n > after).await;
        })
    }

    fn fee(&self, _: Option<u32>) -> ApiResult<Fee> {
        // A flat minimum until blocks fill up; then a little more buys a
        // place in the next one.
        let busy = self.0.pool().len() > 1_000;
        Ok(Fee {
            fee: Micro(if busy {
                MIN_FEE_MICRO.saturating_mul(2)
            } else {
                MIN_FEE_MICRO
            }),
            minimum: Micro(MIN_FEE_MICRO),
        })
    }
}

impl NodeApi {
    fn duty_answer(&self, c: &bhram_ledger::duty::Challenge) -> Option<Vec<u8>> {
        let first = c.record.first_height;
        let bodies: Option<Vec<Hash32>> = (first..first.checked_add(c.record.blocks)?)
            .map(|h| self.block_at(h).ok().map(|(b, _)| b.header.body))
            .collect();
        let (b, _) = self.block_at(c.height).ok()?;
        c.answer(
            &bhram_core::Block::body_bytes(&b.parent_commit, &b.txs),
            &bodies?,
        )
    }
}

fn supply_of(height: u64, s: &bhram_ledger::Supply) -> Supply {
    let module = |id| s.modules.iter().filter(|(m, _)| *m == id).map(|(_, held)| *held).sum();
    // Every module counts, also one that has no line of its own below.
    let modules = s.modules.iter().map(|(_, held)| *held);
    let other = [s.in_notes, s.bonded, s.staked, s.insurance, s.fees_this_epoch, s.burned];
    let total: u128 = modules.chain(other).map(u128::from).sum();
    Supply {
        height,
        cap: Micro(s.cap),
        issued: Micro(s.issued),
        burned: Micro(s.burned),
        remaining: Micro(s.remaining),
        in_notes: Micro(s.in_notes),
        in_bonds: Micro(s.bonded),
        in_stakes: Micro(s.staked),
        in_private_pool: Micro(module(ModuleId::PrivatePool)),
        in_offline: Micro(module(ModuleId::Offline)),
        in_zones: Micro(module(ModuleId::Zones)),
        in_programs: Micro(module(ModuleId::Programs)),
        in_islands: Micro(module(ModuleId::Island)),
        insurance: Micro(s.insurance),
        fees: Micro(s.fees_this_epoch),
        balanced: total == u128::from(s.issued),
    }
}

/// What this validator voted for in this epoch about the emergency lock.
fn own_vote(l: &Ledger, key: &OwnerCommit) -> Option<u64> {
    let id = l.validator_info().into_iter().find(|v| v.key == *key)?.id;
    l.emergency().votes.get(&id).copied()
}

/// What the bond behind this voting key needs.
pub fn own_need(l: &Ledger, key: &OwnerCommit) -> Option<BondNeed> {
    let id = l.validator_info().into_iter().find(|v| v.key == *key)?.id;
    warnings::bonds(l).remove(&id)
}

fn sets(height: u64, set: &bhram_ledger::ValidatorSet, now: Option<&Ledger>) -> Validators {
    let mut list = Vec::new();
    match now {
        Some(l) => {
            let mut needs = warnings::bonds(l);
            for v in l.validator_info() {
                list.push(Validator {
                    id: v.id.to_string(),
                    key: v.key.to_string(),
                    owner: addr(&v.owner),
                    bond: Some(Micro(v.bond)),
                    weight: Micro(set.get(&v.key).map_or(0, |m| m.weight)),
                    banned: v.banned,
                    chain: Some(BondChain {
                        number: v.chain.number,
                        first_height: v.chain.first_height,
                    }),
                    need: needs.remove(&v.id),
                });
            }
        }
        None => {
            for m in set.members() {
                list.push(Validator {
                    id: String::new(),
                    key: m.id.to_string(),
                    owner: String::new(),
                    bond: None,
                    weight: Micro(m.weight),
                    banned: false,
                    chain: None,
                    need: None,
                });
            }
        }
    }
    Validators {
        height,
        total_weight: Micro(set.total()),
        quorum: Micro(set.quorum()),
        validators: list,
        raw: hex::encode(set.to_bytes()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_supply_counts_the_money_of_every_module() {
        let ids: Vec<ModuleId> = (0..=u8::MAX).filter_map(ModuleId::from_u8).collect();
        assert!(ids.contains(&ModuleId::Programs) && ids.contains(&ModuleId::Island));
        let modules: Vec<_> = ids.iter().zip(1..).map(|(id, n)| (*id, 1u64 << n)).collect();
        let held: u64 = modules.iter().map(|m| m.1).sum();
        let mut s = bhram_ledger::Supply {
            cap: u64::MAX, issued: held + 1000 + 7, minted: 0, burned: 7, remaining: 0, in_notes: 1000,
            bonded: 0, staked: 0, modules, insurance: 0, fees_this_epoch: 0,
        };
        let got = supply_of(3, &s);
        assert!(got.balanced, "{got:?}");
        let shown = [got.in_private_pool, got.in_offline, got.in_zones, got.in_programs, got.in_islands];
        assert_eq!(shown.iter().map(|m| m.0).sum::<u64>(), held, "each has its own line");
        s.issued += 1;
        assert!(!supply_of(3, &s).balanced);
    }
}
