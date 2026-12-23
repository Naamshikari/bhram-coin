//! The whole state as bytes, so a node can restart without replaying
//! from genesis. A snapshot proves itself: its root must be the one in
//! the header of the block it was taken after, and that header is
//! covered by a commit.

use crate::checking::Checking;
use crate::duty::EpochRecord;
use crate::error::{Error, Result};
use crate::genesis::Genesis;
use crate::module::{Module, ModuleState, Store};
use crate::params::MAX_VALIDATORS;
use crate::state::{check_modules, Ledger, Totals};
use crate::table::Table;
use crate::validators::ValidatorSet;
use bhram_core::encoding::{put_length, put_list};
use bhram_core::{BlockHeader, Decode, Encode, GenesisHash, Hash32, OwnerCommit, Reader};
use rpds::RedBlackTreeMapSync as Map;
use std::collections::BTreeMap;
use std::sync::Arc;

const MAGIC: u32 = 0x4248_5232;

impl Ledger {
    pub fn snapshot(&self) -> Vec<u8> {
        let mut o = Vec::new();
        MAGIC.encode(&mut o);
        self.genesis_hash.encode(&mut o);
        self.encode_head(&mut o);
        self.notes.encode(&mut o);
        self.validators.encode(&mut o);
        self.key_owner.encode(&mut o);
        self.unbond_of.encode(&mut o);
        self.stakes.encode(&mut o);
        self.answered.encode(&mut o);
        self.faucet.encode(&mut o);
        self.recoveries.encode(&mut o);
        self.heir_depth.encode(&mut o);
        self.checking.claims.encode(&mut o);
        self.checking.old.encode(&mut o);
        self.last_set.encode(&mut o);
        self.next_set.encode(&mut o);
        self.records.encode(&mut o);
        self.proofs.encode(&mut o);
        put_list(&mut o, &self.epoch_hashes);
        let epochs: Vec<EpochRecord> = self.epochs.values().copied().collect();
        put_list(&mut o, &epochs);
        put_length(&mut o, self.modules.len());
        for (id, m) in &self.modules {
            o.push(*id as u8);
            m.bucket.encode(&mut o);
            m.store.0.encode(&mut o);
        }
        o
    }

    /// `header` must be the final header of the snapshot's height; the
    /// caller has checked its commit.
    pub fn restore(genesis: &Genesis, bytes: &[u8], header: &BlockHeader) -> Result<Self> {
        Self::restore_with(genesis, Vec::new(), bytes, header)
    }

    pub fn restore_with(
        genesis: &Genesis,
        modules: Vec<Arc<dyn Module>>,
        bytes: &[u8],
        header: &BlockHeader,
    ) -> Result<Self> {
        let running = check_modules(genesis, modules)?;
        let r = &mut Reader::new(bytes);
        if r.u32()? != MAGIC || GenesisHash::decode(r)? != genesis.hash() {
            return Err(Error::Snapshot("other format or network"));
        }
        let (height, time_ms, epoch) = (r.u64()?, r.u64()?, r.u64()?);
        let (epoch_ends_ms, epoch_first) = (r.u64()?, r.u64()?);
        let (epoch_opened_ms, min_bond) = (r.u64()?, r.u64()?);
        let (old_min_bond, raised_ms) = (r.u64()?, r.u64()?);
        let seed = r.option()?;
        let duty_stake = r.u64()?;
        let (load_base_next, load_base, proofs_from) = (r.u64()?, r.u64()?, r.u64()?);
        let (faucet_block, evidence_block) = (r.u64()?, r.u32()?);
        let (module_notes, free_module_txs, verify_units) = (r.u32()?, r.u32()?, r.u32()?);
        let totals = Totals::decode(r)?;
        let mut signed = BTreeMap::new();
        for _ in 0..r.length(MAX_VALIDATORS * 2, "voters")? {
            signed.insert(OwnerCommit::decode(r)?, r.u64()?);
        }
        let mix = Hash32::decode(r)?;
        let chains_block = r.u32()?;
        let emergency = crate::emergency::Emergency::read(r)?;
        let emergency_block = r.u32()?;
        let tally = crate::outside::Tally::decode(r)?;
        let drawn_day = r.u64()?;
        let mut drawn = BTreeMap::new();
        for _ in 0..r.length(MAX_VALIDATORS, "seats")? {
            drawn.insert(OwnerCommit::decode(r)?, r.u64()?);
        }
        let mut checking = Checking::read_head(r)?;
        let mut l = Self {
            genesis: Arc::new(genesis.clone()),
            genesis_hash: genesis.hash(),
            height,
            tip: header.hash(),
            tip_header: Some(header.clone()),
            time_ms,
            epoch,
            epoch_ends_ms,
            epoch_first,
            epoch_opened_ms,
            min_bond,
            old_min_bond,
            raised_ms,
            seed,
            duty_stake,
            load_base_next,
            load_base,
            proofs_from,
            totals,
            notes: Table::read(r)?,
            validators: Table::read(r)?,
            key_owner: Table::read(r)?,
            unbond_of: Table::read(r)?,
            stakes: Table::read(r)?,
            answered: Table::read(r)?,
            faucet: Table::read(r)?,
            recoveries: Table::read(r)?,
            heir_depth: Table::read(r)?,
            checking: {
                checking.claims = Table::read(r)?;
                checking.old = Table::read(r)?;
                checking
            },
            faucet_block,
            evidence_block,
            signed,
            mix,
            drawn,
            drawn_day,
            chains_block,
            emergency,
            emergency_block,
            tally,
            last_set: Arc::new(ValidatorSet::decode(r)?),
            next_set: Arc::new(ValidatorSet::decode(r)?),
            records: Arc::new(Decode::decode(r)?),
            proofs: Arc::new(Decode::decode(r)?),
            epoch_hashes: Arc::new(r.list(1 << 20, "blocks")?),
            epochs: Map::new_sync(),
            epoch_table: Table::new(),
            modules: BTreeMap::new(),
            running,
            module_notes,
            free_module_txs,
            verify_units,
            root: Hash32::default(),
        };
        for e in r.list::<EpochRecord>(1 << 26, "epochs")? {
            l.epoch_table.insert(e.key(), e);
            l.epochs.insert_mut(e.first_height, e);
        }
        let ids: Vec<_> = l.running.iter().map(|m| m.id()).collect();
        if r.length(8, "modules")? != ids.len() {
            return Err(Error::Snapshot("other modules"));
        }
        for id in ids {
            if r.u8()? != id as u8 {
                return Err(Error::Snapshot("other modules"));
            }
            let bucket = r.u64()?;
            let store = Store(Table::read(r)?);
            l.modules.insert(id, ModuleState { bucket, store });
        }
        if r.remaining() != 0 {
            return Err(Error::Snapshot("trailing bytes"));
        }
        l.root = l.compute_root();
        if l.height != header.height || l.root != header.state_root {
            return Err(Error::Snapshot("does not match the final header"));
        }
        l.audit()?;
        Ok(l)
    }
}
