//! This node's part in zones: it passes payments for them on, keeps the
//! coins of the zones it serves or its owner uses, and makes their steps.
//! The thinking is in `bhram_zones::Desk`; here are disk, network, clock.
//!
//! It follows the *stored* blocks and hands its steps in like any payment.
//! So it knows nothing of how blocks come to be, and no voting code knows
//! of it.
use crate::api::now_ms;
use crate::shared::{Shared, Taken};
use bhram_consensus::KeySigner;
use bhram_core::{Block, Decode, Encode, Hash32, ModuleProof, OwnerCommit, Payload, Reader, Tx, TxHash};
use bhram_net::Network;
use bhram_store::{Store, StoreError};
use bhram_zones::{look, Book, Desk, MainSide, Offer, OfferError, Order, StepData, Taken as Item};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::watch;

/// Books are written to disk after this many blocks.
const SAVE_EVERY: u64 = 200;
/// Payments said again at a time.
const REPEATS: usize = 50;

#[derive(Default)]
pub struct Zones {
    inner: Mutex<Inner>,
}
#[derive(Default)]
struct Inner {
    desk: Desk,
    /// The last block the desk has seen.
    at: u64,
    saved: u64,
    dir: Option<PathBuf>,
}

/// Where a zone payment ended up: these keys, then its id; the value is
/// the height of the main block.
const DONE: &[u8] = b"zones/done/";
const REFUSED: &[u8] = b"zones/refused/";

/// For the store's index: every zone payment in this block.
pub fn index(block: &Block) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut out = Vec::new();
    let height = block.header.height.to_be_bytes().to_vec();
    let mut put = |kind: &[u8], tx: &Tx| out.push(([kind, &tx.hash().0].concat(), height.clone()));
    for tx in &block.txs {
        let (Payload::Module { kind: bhram_zones::STEP, .. }, ModuleProof::Raw(data)) = (&tx.payload, &tx.proof) else {
            continue;
        };
        // It is final, so it parses.
        let Ok(d) = StepData::from_bytes(data) else { continue };
        for t in &d.taken {
            match t {
                Item::Coins { .. } => {}
                Item::Done(tx) => put(DONE, tx),
                Item::Refused(tx) => put(REFUSED, tx),
            }
        }
        d.txs.iter().for_each(|tx| put(DONE, tx));
    }
    out
}
/// (carried out, height)
pub fn found(store: &Store, tx: &[u8; 32]) -> Result<Option<(bool, u64)>, StoreError> {
    for (kind, good) in [(DONE, true), (REFUSED, false)] {
        let row = store.index_last(&[kind, tx.as_slice()].concat(), 1)?;
        if let Some((_, v)) = row.first() {
            let h = v.as_slice().try_into().map(u64::from_be_bytes);
            return h
                .map(|h| Some((good, h)))
                .map_err(|_| StoreError::Corrupt("a zone payment in the index".into()));
        }
    }
    Ok(None)
}

impl Zones {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The books on disk, then the blocks since.
    pub fn open(&self, shared: &Shared, dir: PathBuf) {
        let mut i = self.lock();
        i.at = shared.ledger().height();
        i.dir = Some(dir.clone());
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if f.path().extension().is_none_or(|e| e != "zone") {
                continue;
            }
            let read = std::fs::read(f.path()).ok().and_then(|b| {
                let (h, b) = b.split_first_chunk()?;
                let mut r = Reader::new(b);
                let book = Book::decode(&mut r).ok().filter(|_| r.remaining() == 0)?;
                Some((u64::from_be_bytes(*h), book))
            });
            let done = match read {
                Some((h, book)) => {
                    let zone = book.zone;
                    i.keep(shared, book, h).or_else(|_| i.read(shared, zone))
                }
                None => Err("it cannot be read".into()),
            };
            if let Err(e) = done {
                // A zone that everybody left is no fault.
                tracing::info!(file = %f.path().display(), why = %e, "a zone is not kept any more");
                let _ = std::fs::remove_file(f.path());
            }
        }
    }

    /// A payment for a zone, from a neighbour or from the own wallet.
    pub fn take(&self, shared: &Shared, o: Offer) -> Taken {
        let ledger = shared.ledger();
        let mut i = self.lock();
        match look(&ledger, now_ms(), |v| i.desk.take(v, o)) {
            Err(e) | Ok(Err(OfferError::Bad(e))) => Taken::Refused(e.to_string()),
            Ok(Ok(new)) => Taken::Pending { new },
            Ok(Err(e @ OfferError::Conflict)) => Taken::Refused(e.to_string()),
            // Nobody's fault: a step came in between, or it is busy here.
            Ok(Err(e @ (OfferError::Old | OfferError::Full))) => Taken::Later(e.to_string()),
        }
    }

    /// Keep this zone from now on. Reads it from the stored blocks.
    pub fn keep(&self, shared: &Shared, zone: Hash32) -> Result<(), String> {
        let mut i = self.lock();
        if i.desk.book(&zone).is_some() {
            return Ok(());
        }
        i.read(shared, zone)?;
        i.save();
        Ok(())
    }
    pub fn kept(&self, zone: &Hash32) -> bool {
        self.lock().desk.book(zone).is_some()
    }
    pub fn with_book<R>(&self, zone: &Hash32, f: impl FnOnce(&Book) -> R) -> Option<R> {
        self.lock().desk.book(zone).map(f)
    }
    pub fn waits(&self, tx: &TxHash) -> bool {
        self.lock().desk.waits(tx)
    }
    /// The step a zone needs now, for somebody else's signature.
    pub fn step(&self, shared: &Shared, zone: &Hash32, author: OwnerCommit, payee: OwnerCommit) -> Result<Option<Tx>, String> {
        let by = Order { author, payee, help: true };
        let mut i = self.lock();
        i.catch_up(shared);
        let made = look(&shared.ledger(), now_ms(), |v| i.desk.make(v, &by, zone));
        let made = made.and_then(|m| m).map_err(|e| e.to_string())?;
        Ok(made.map(|m| m.tx))
    }

    /// Everything that is due now. Returns the steps, signed.
    fn work(&self, shared: &Shared, key: Option<&KeySigner>) -> Vec<Tx> {
        let mut i = self.lock();
        i.catch_up(shared);
        if i.at >= i.saved.saturating_add(SAVE_EVERY) {
            i.save();
        }
        let Some(key) = key else { return vec![] };
        let me = key.key.commit();
        let ledger = shared.ledger();
        let missing = look(&ledger, now_ms(), |v| i.desk.missing(v, &me));
        for zone in missing.and_then(|m| m).unwrap_or_default() {
            match i.read(shared, zone) {
                Ok(()) => tracing::info!(%zone, "this validator serves a zone"),
                Err(e) => tracing::error!(%zone, why = %e, "this validator serves a zone and cannot read it"),
            }
        }
        let made = look(&ledger, now_ms(), |v| {
            let Some(b) = v.bonded(&me) else { return vec![] };
            let by = Order { author: me, payee: b.owner, help: true };
            i.desk.due(v, &by)
        });
        let mut out = Vec::new();
        for m in made.unwrap_or_default() {
            let mut tx = m.tx;
            match tx.sign(&key.key) {
                Ok(()) => out.push(tx),
                Err(e) => tracing::error!(error = %e, "a zone's step is not signed"),
            }
        }
        out
    }
    fn repeats(&self, shared: &Shared) -> Vec<Tx> {
        self.lock().desk.repeats(&shared.ledger().genesis_hash(), REPEATS)
    }
}

impl Inner {
    fn catch_up(&mut self, shared: &Shared) {
        let tip = shared.ledger().height();
        while self.at < tip {
            let h = self.at.saturating_add(1);
            let Ok(block) = block_at(&shared.store, h) else { return };
            // Whatever went wrong is read again from the start.
            let broken = self.desk.block(&block);
            self.at = h;
            for zone in broken {
                tracing::error!(%zone, height = h, "the copy of a zone went wrong; reading it again");
                if let Err(e) = self.read(shared, zone) {
                    tracing::error!(%zone, why = %e, "it cannot be read");
                }
            }
        }
    }
    /// `book` is right after block `h`: bring it to where the ledger is.
    fn keep(&mut self, shared: &Shared, mut book: Book, h: u64) -> Result<(), String> {
        for h in h.saturating_add(1)..=self.at {
            book.follow(&block_at(&shared.store, h)?)
                .map_err(|e| format!("block {h}: {e}"))?;
        }
        let ledger = shared.ledger();
        if ledger.height() != self.at {
            return Err("a new block came in between; try again".into());
        }
        look(&ledger, now_ms(), |v| self.desk.keep(v, book))
            .and_then(|k| k)
            .map_err(|e| e.to_string())
    }
    /// From the zone's opening on, out of the stored blocks.
    fn read(&mut self, shared: &Shared, zone: Hash32) -> Result<(), String> {
        let ledger = shared.ledger();
        let store = ledger
            .module_store(bhram_ledger::ModuleId::Zones)
            .ok_or("this network has no zones")?;
        let z = MainSide::zone(store, &zone).map_err(|_| "there is no such zone")?;
        self.catch_up(shared);
        self.keep(shared, Book::new(zone), z.opened.saturating_sub(1))
    }
    fn save(&mut self) {
        self.saved = self.at;
        let Some(dir) = &self.dir else { return };
        if self.desk.books().next().is_none() {
            return;
        }
        if let Err(e) = std::fs::create_dir_all(dir) {
            tracing::warn!(error = %e, "zones are not saved; the next start takes longer");
            return;
        }
        for b in self.desk.books() {
            let bytes = [self.at.to_be_bytes().as_slice(), &b.to_bytes()].concat();
            if let Err(e) = bhram_net::write_atomic(&dir.join(format!("{}.zone", b.zone)), &bytes) {
                tracing::warn!(error = %e, zone = %b.zone, "a zone is not saved; the next start takes longer");
            }
        }
    }
}

fn block_at(store: &Store, h: u64) -> Result<Block, String> {
    let b = store.block(h).map_err(|e| e.to_string())?;
    let b = b.ok_or_else(|| format!("block {h} is not kept here any more"))?;
    Block::from_bytes(&b.block).map_err(|e| e.to_string())
}

/// Runs as long as the node does.
pub async fn serve(shared: Arc<Shared>, net: Network, key: Option<KeySigner>, mut stop: watch::Receiver<bool>) {
    let mut tick = 0u64;
    loop {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            _ = stop.changed() => break,
        }
        tick = tick.wrapping_add(1);
        let (shared, net, key) = (shared.clone(), net.clone(), key.clone());
        let done = tokio::task::spawn_blocking(move || {
            for tx in shared.zones.work(&shared, key.as_ref()) {
                let raw = tx.to_bytes();
                match shared.take(&raw, false).1 {
                    Taken::Pending { .. } => {
                        tracing::info!(step = %tx.hash(), "a zone's step sent");
                        let _ = net.repeat_tx(&raw);
                    }
                    Taken::Final { .. } => {}
                    // Another one was faster.
                    why => tracing::debug!(?why, "a zone's step was not taken"),
                }
            }
            if tick.is_multiple_of(20) {
                for tx in shared.zones.repeats(&shared) {
                    let _ = net.repeat_tx(&tx.to_bytes());
                }
            }
        });
        if done.await.is_err() {
            tracing::error!("the work on zones failed");
        }
    }
    let _ = tokio::task::spawn_blocking(move || shared.zones.lock().save()).await;
}
