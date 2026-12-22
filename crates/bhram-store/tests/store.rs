use bhram_store::{
    read_archive, FinalBlock, Hash, Item, Options, Store, StoreError, StoredBlock, COMMIT_EVERY,
};
use redb::{backends::InMemoryBackend, BackendError, StorageBackend};
use std::path::Path;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const NET: &str = "bhram-test";
const GEN: Hash = [7; 32];
fn opts() -> Options {
    Options {
        reserve_bytes: 0,
        ..Options::default()
    }
}
fn open(dir: &Path) -> Store {
    Store::open(dir, NET, GEN, opts()).unwrap()
}
fn id(tag: u8, n: u64) -> Hash {
    let mut h = [tag; 32];
    h[..8].copy_from_slice(&n.to_le_bytes());
    h
}
fn tx(id: Hash) -> Item {
    Item {
        id,
        is_tx: true,
        detail: id.to_vec(),
    }
}
fn block(h: u64) -> FinalBlock {
    FinalBlock {
        height: h,
        hash: id(1, h),
        block: format!("block {h}").repeat(20).into_bytes(),
        commit: Some(format!("commit {h}").into_bytes()),
        items: vec![tx(id(2, h)), tx(id(3, h))],
        touched: vec![([9; 32], 0), ([9; 32], 1), ([8; 32], 1)],
        notes_created: vec![([9; 32], id(5, h))],
        notes_spent: if h > 3 { vec![([9; 32], id(5, h - 3))] } else { vec![] },
        index: vec![(format!("a/{h:03}").into_bytes(), vec![h as u8]), (b"b/one".to_vec(), vec![h as u8])],
        next_set: (h == 4 || h == 7).then(|| vec![h as u8]),
        checkpoint: h.is_multiple_of(10).then(|| vec![h as u8; 700_000]),
    }
}

fn restored(b: StoredBlock) -> FinalBlock {
    FinalBlock {
        height: b.height,
        hash: b.hash,
        block: b.block,
        commit: b.commit,
        ..FinalBlock::default()
    }
}

#[test]
fn old_certificates_go_and_the_needed_ones_stay() {
    let dir = tempfile::tempdir().unwrap();
    let s = open(dir.path());
    for h in 1..=140 {
        let mut b = block(h);
        b.commit = Some(vec![h as u8; 10_000]);
        b.next_set = (h == 50).then(|| vec![1]);
        if (100..104).contains(&h) {
            b.block = vec![h as u8; 40_000];
        }
        s.append(&b).unwrap();
    }
    let before = s.sizes().unwrap();
    assert!(before.commits >= 1_400_000 && before.blocks > 0 && before.indexes > 0);
    let (n, bytes) = s.prune_commits(130, 100_000).unwrap();
    // Whole stretches of 32 below 130: up to 128.
    let kept: Vec<u64> = (1..=140).filter(|h| s.block(*h).unwrap().unwrap().commit.is_some()).collect();
    let mut want = vec![32, 50, 64, 96];
    want.push(101);
    want.extend(128..=140);
    assert_eq!(kept, want, "every 32nd, the last of a set, and between large blocks");
    assert_eq!((n, bytes), (140 - kept.len() as u64, (140 - kept.len() as u64) * 10_000));
    // Every record also has its height as key, 8 bytes.
    assert_eq!(s.sizes().unwrap().commits, before.commits - bytes - 8 * n);
    assert_eq!(s.prune_commits(130, 100_000).unwrap(), (0, 0));
    assert_eq!(s.verify(None).unwrap(), 140);
    // The certificate of the newest block is never among them.
    s.prune_commits(u64::MAX, usize::MAX).unwrap();
    assert!(s.block(140).unwrap().unwrap().commit.is_some());
    drop(s);
    let s = open(dir.path());
    assert_eq!(s.verify(None).unwrap(), 140);
    let file = dir.path().join("backup");
    s.export(&file).unwrap();
    let copy = open(&dir.path().join("copy"));
    let mut open_run = 0;
    read_archive(&file, NET, GEN, |b| {
        open_run = if b.commit.is_some() { 0 } else { open_run + 1 };
        assert!(open_run < COMMIT_EVERY);
        // Someone who copies it has the same gaps.
        copy.append(&restored(b))
    })
    .unwrap();
    assert_eq!(copy.verify(None).unwrap(), 140);
    assert!(copy.block(2).unwrap().unwrap().commit.is_none());
    assert_eq!(open_run, 0, "a backup ends with a certificate");
}

#[test]
fn power_loss_while_certificates_are_dropped() {
    let base = Disk::from(vec![]);
    let s = Store::open_with_backend(base.clone(), NET, GEN, opts()).unwrap();
    for h in 1..=70 {
        s.append(&block(h)).unwrap();
    }
    drop(s);
    let start = base.after_power_loss();
    for fuse in 0.. {
        let disk = Disk::from(start.clone());
        let s = Store::open_with_backend(disk.clone(), NET, GEN, opts()).unwrap();
        disk.0.fuse.store(fuse, Ordering::SeqCst);
        let done = s.prune_commits(70, usize::MAX).is_ok();
        let image = disk.after_power_loss();
        std::mem::forget(s);
        let after = Store::open_with_backend(Disk::from(image), NET, GEN, opts()).unwrap();
        assert_eq!(after.verify(None).unwrap(), 70);
        after.prune_commits(70, usize::MAX).unwrap();
        let kept = (1..=70).filter(|h| after.block(*h).unwrap().unwrap().commit.is_some());
        assert_eq!(kept.collect::<Vec<_>>(), [4, 7, 32, 64, 65, 66, 67, 68, 69, 70]);
        if done {
            assert!(fuse > 4, "the cut points were exercised");
            break;
        }
    }
}

#[test]
fn blocks_survive_reopen_with_every_index() {
    let dir = tempfile::tempdir().unwrap();
    {
        let s = open(dir.path());
        assert_eq!(s.tip().unwrap(), None);
        for h in 1..=25 {
            s.append(&block(h)).unwrap();
        }
    }
    let s = open(dir.path());
    assert_eq!(s.tip().unwrap().unwrap().height, 25);
    let b = s.block(13).unwrap().unwrap();
    assert_eq!((b.block, b.commit), (block(13).block, block(13).commit));
    assert_eq!(s.find_tx(&id(3, 13)).unwrap(), Some((13, 1)));
    assert_eq!(s.find_tx(&id(4, 13)).unwrap(), None);
    assert_eq!(s.hashes(24, 9).unwrap(), [id(1, 24), id(1, 25)]);
    let key = |h: u64| (format!("{h:03}").into_bytes(), vec![h as u8]);
    assert_eq!(s.index_after(b"a/", None, 2).unwrap(), [key(1), key(2)]);
    assert_eq!(s.index_after(b"a/", Some(b"023"), 9).unwrap(), [key(24), key(25)]);
    assert_eq!(s.index_last(b"a/", 2).unwrap(), [key(25), key(24)]);
    assert_eq!(s.index_last(b"a", 99).unwrap().len(), 25);
    assert_eq!(s.index_after(b"b/", None, 9).unwrap(), [(b"one".to_vec(), vec![1])]);
    assert!(s.index_after(b"c/", None, 9).unwrap().is_empty());
    assert_eq!(s.checkpoint().unwrap(), Some((20, vec![20; 700_000])));
    assert_eq!(s.verify(None).unwrap(), 25);
    assert!(s.save_checkpoint(24, b"x").is_err());
    s.save_checkpoint(25, b"clean stop").unwrap();
    assert_eq!(s.checkpoint().unwrap(), Some((25, b"clean stop".to_vec())));
}

#[test]
fn history_pages_newest_first_without_gaps_or_repeats() {
    let dir = tempfile::tempdir().unwrap();
    let s = open(dir.path());
    for h in 1..=10 {
        s.append(&block(h)).unwrap();
    }
    let mut seen = vec![];
    let mut before = None;
    loop {
        let page = s.history(&[9; 32], before, 3).unwrap();
        let Some(last) = page.last() else { break };
        before = Some((last.height, last.index));
        seen.extend(page.iter().map(|i| (i.height, i.index)));
    }
    let want: Vec<_> = (1..=10).rev().flat_map(|h| [(h, 1), (h, 0)]).collect();
    assert_eq!(seen, want);
    assert_eq!(s.history(&[8; 32], None, 100).unwrap().len(), 10);
    assert!(s.history(&[1; 32], None, 100).unwrap().is_empty());
}

#[test]
fn a_height_is_never_skipped_or_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let s = open(dir.path());
    assert!(matches!(
        s.append(&block(2)),
        Err(StoreError::NotNext { expected: 1, got: 2 })
    ));
    s.append(&block(1)).unwrap();
    assert!(matches!(s.append(&block(1)), Err(StoreError::NotNext { .. })));
    // The same transaction cannot become final twice, and the refusal
    // leaves no half-written block and a usable store.
    let mut again = block(2);
    again.items = vec![tx(id(9, 1)), tx(id(2, 1))];
    assert!(matches!(s.append(&again), Err(StoreError::Refused { .. })));
    assert_eq!(s.tip().unwrap().unwrap().height, 1);
    assert_eq!(s.find_tx(&id(9, 1)).unwrap(), None);
    // Neither can a note that is not there be spent.
    let mut ghost = block(2);
    ghost.notes_spent = vec![([9; 32], id(5, 77))];
    assert!(matches!(s.append(&ghost), Err(StoreError::Refused { .. })));
    s.append(&block(2)).unwrap();
}

#[test]
fn unspent_notes_and_item_details() {
    let dir = tempfile::tempdir().unwrap();
    let s = open(dir.path());
    for h in 1..=10 {
        s.append(&block(h)).unwrap();
    }
    let want: Vec<_> = (8..=10).map(|h| id(5, h)).collect();
    assert_eq!(s.owned(&[9; 32], None, 10).unwrap(), want);
    assert_eq!(s.owned(&[9; 32], None, 2).unwrap(), want[..2]);
    assert_eq!(s.owned(&[9; 32], Some(want[1]), 2).unwrap(), want[2..]);
    assert!(s.owned(&[8; 32], None, 9).unwrap().is_empty());
    assert_eq!(s.item(4, 1).unwrap(), Some(id(3, 4).to_vec()));
    assert_eq!(s.item(4, 2).unwrap(), None);
    let sets = [4, 5, 7, 8, 99].map(|h| s.set_at(h).unwrap());
    assert_eq!(sets, [None, Some(vec![4]), Some(vec![4]), Some(vec![7]), Some(vec![7])]);
}

/// N12: two programs on one data folder.
#[test]
fn a_second_program_cannot_open_the_same_folder() {
    let dir = tempfile::tempdir().unwrap();
    let _first = open(dir.path());
    assert!(matches!(
        Store::open(dir.path(), NET, GEN, opts()),
        Err(StoreError::InUse)
    ));
}

#[test]
fn another_genesis_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    open(dir.path()).append(&block(1)).unwrap();
    for (net, gen) in [(NET, [1; 32]), ("other", GEN)] {
        assert!(matches!(
            Store::open(dir.path(), net, gen, opts()),
            Err(StoreError::WrongNetwork)
        ));
    }
}

#[test]
fn pruning_keeps_enough_to_rebuild_the_state() {
    let dir = tempfile::tempdir().unwrap();
    let s = open(dir.path());
    for h in 1..=9 {
        s.append(&block(h)).unwrap();
    }
    assert_eq!(s.prune(9).unwrap(), 0, "no checkpoint yet: keep everything");
    for h in 10..=35 {
        s.append(&block(h)).unwrap();
    }
    // Checkpoints 20 and 30 are kept; blocks after 20 must stay.
    assert_eq!(s.prune(34).unwrap(), 20);
    assert_eq!(s.first_height().unwrap(), Some(21));
    assert!(s.block(20).unwrap().is_none());
    assert_eq!(s.find_tx(&id(2, 3)).unwrap(), Some((3, 0)));
    assert!(s.export(&dir.path().join("x")).is_err(), "cannot back up holes");
    drop(s);
    let s = open(dir.path());
    s.append(&block(36)).unwrap();
}

#[test]
fn backup_round_trip_and_every_kind_of_damage() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("backup.bhram");
    let s = open(&dir.path().join("a"));
    for h in 1..=12 {
        s.append(&block(h)).unwrap();
    }
    let sum = s.export(&file).unwrap();
    let fresh = open(&dir.path().join("b"));
    let got = read_archive(&file, NET, GEN, |b| fresh.append(&restored(b))).unwrap();
    assert_eq!(sum, got);
    assert_eq!(fresh.tip().unwrap(), s.tip().unwrap());
    assert!(!dir.path().join("backup.part").exists());

    let good = std::fs::read(&file).unwrap();
    let bad = dir.path().join("bad");
    let reads = |bytes: &[u8]| {
        std::fs::write(&bad, bytes).unwrap();
        let mut calls = 0;
        let r = read_archive(&bad, NET, GEN, |_| {
            calls += 1;
            Ok(())
        });
        assert_eq!(calls, 0, "no block is used from a damaged file");
        r.unwrap_err()
    };
    for cut in [0, 7, 40, 100, good.len() - 33, good.len() - 1] {
        reads(&good[..cut]);
    }
    for i in (0..good.len()).step_by(37) {
        let mut b = good.clone();
        b[i] ^= 1;
        reads(&b);
    }
    let mut b = good.clone();
    b.push(0);
    reads(&b);
    // A length field asking for the moon must not be believed.
    let mut b = good;
    b[8..16].fill(0xff);
    reads(&b);
}

/// Memory backend that forgets unsynced writes on "power loss" and can
/// run out of room.
#[derive(Debug, Clone)]
struct Disk(Arc<DiskInner>);
#[derive(Debug)]
struct DiskInner {
    live: InMemoryBackend,
    synced: Mutex<Vec<u8>>,
    writes: AtomicU64,
    /// Operations allowed before power is cut (negative = no cut).
    fuse: AtomicI64,
    capacity: AtomicU64,
}
impl Disk {
    fn from(bytes: Vec<u8>) -> Self {
        let live = InMemoryBackend::new();
        live.set_len(bytes.len() as u64).unwrap();
        if !bytes.is_empty() {
            live.write(0, &bytes).unwrap();
        }
        Disk(Arc::new(DiskInner {
            live,
            synced: Mutex::new(bytes),
            writes: AtomicU64::new(0),
            fuse: AtomicI64::new(-1),
            capacity: AtomicU64::new(u64::MAX),
        }))
    }
    fn step(&self) -> Result<(), BackendError> {
        self.0.writes.fetch_add(1, Ordering::SeqCst);
        match self.0.fuse.load(Ordering::SeqCst) {
            0 => Err(std::io::Error::other("power cut").into()),
            n if n > 0 => {
                self.0.fuse.fetch_sub(1, Ordering::SeqCst);
                Ok(())
            }
            _ => Ok(()),
        }
    }
    fn room(&self, end: u64) -> Result<(), BackendError> {
        if end > self.0.capacity.load(Ordering::SeqCst) {
            return Err(std::io::Error::from(std::io::ErrorKind::StorageFull).into());
        }
        Ok(())
    }
    fn after_power_loss(&self) -> Vec<u8> {
        self.0.synced.lock().unwrap().clone()
    }
}
impl StorageBackend for Disk {
    fn len(&self) -> Result<u64, BackendError> {
        self.0.live.len()
    }
    fn read(&self, o: u64, out: &mut [u8]) -> Result<(), BackendError> {
        self.0.live.read(o, out)
    }
    fn set_len(&self, len: u64) -> Result<(), BackendError> {
        self.step()?;
        self.room(len)?;
        self.0.live.set_len(len)
    }
    fn sync_data(&self) -> Result<(), BackendError> {
        self.step()?;
        let mut all = vec![0; self.0.live.len()? as usize];
        self.0.live.read(0, &mut all)?;
        *self.0.synced.lock().unwrap() = all;
        Ok(())
    }
    fn write(&self, o: u64, data: &[u8]) -> Result<(), BackendError> {
        self.step()?;
        self.0.live.write(o, data)
    }
}

/// N8: cut the power after every single disk operation of a commit.
/// Whatever is on the disk afterwards must open, hold every block that
/// was reported final, and contain no partial block.
#[test]
fn power_loss_at_any_moment_loses_no_final_block() {
    let base = Disk::from(vec![]);
    let s = Store::open_with_backend(base.clone(), NET, GEN, opts()).unwrap();
    for h in 1..=9 {
        s.append(&block(h)).unwrap();
    }
    drop(s);
    let start = base.after_power_loss();
    let mut cuts = 0;
    for fuse in 0.. {
        let disk = Disk::from(start.clone());
        let s = Store::open_with_backend(disk.clone(), NET, GEN, opts()).unwrap();
        disk.0.fuse.store(fuse, Ordering::SeqCst);
        // Block 10 also writes a large checkpoint.
        let done = [10, 11].map(|h| s.append(&block(h)).is_ok());
        let image = disk.after_power_loss();
        std::mem::forget(s); // a real crash runs no destructor
        let after = Store::open_with_backend(Disk::from(image), NET, GEN, opts()).unwrap();
        let tip = after.tip().unwrap().unwrap().height;
        let reported = 9 + done.iter().filter(|d| **d).count() as u64;
        assert!(tip >= reported && tip <= reported + 1, "cut {fuse}: {tip} vs {reported}");
        assert_eq!(after.verify(None).unwrap(), tip);
        assert_eq!(after.find_tx(&id(2, tip + 1)).unwrap(), None);
        assert_eq!(after.checkpoint().unwrap().map(|c| c.0), (tip >= 10).then_some(10));
        cuts += 1;
        if done == [true, true] {
            break;
        }
    }
    assert!(cuts > 5, "the cut points were exercised ({cuts})");
}

#[test]
fn disk_full_stops_writes_keeps_reads_and_recovers() {
    let disk = Disk::from(vec![]);
    let s = Store::open_with_backend(disk.clone(), NET, GEN, opts()).unwrap();
    let mut h = 1;
    let cap = disk.len().unwrap() + 3_000_000;
    disk.0.capacity.store(cap, Ordering::SeqCst);
    let err = loop {
        let mut b = block(h);
        b.block = vec![h as u8; 400_000];
        match s.append(&b) {
            Ok(()) => h += 1,
            Err(e) => break e,
        }
        assert!(h < 1000);
    };
    assert!(matches!(err, StoreError::DiskFull), "{err}");
    assert!(!s.writable());
    disk.0.capacity.store(u64::MAX, Ordering::SeqCst);
    assert!(matches!(s.append(&block(h)), Err(StoreError::ReadOnly)));
    let image = disk.after_power_loss();
    drop(s);
    let s = Store::open_with_backend(Disk::from(image), NET, GEN, opts()).unwrap();
    assert_eq!(s.tip().unwrap().unwrap().height, h - 1);
    s.append(&block(h)).unwrap();
}

#[test]
fn a_nearly_full_disk_is_refused_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let o = Options {
        reserve_bytes: u64::MAX,
        ..Options::default()
    };
    let s = Store::open(dir.path(), NET, GEN, o).unwrap();
    assert!(matches!(s.append(&block(1)), Err(StoreError::DiskFull)));
    assert!(s.writable(), "it recovers without a restart");
}

/// N8: real damage must not be hidden as a harmless torn tail.
#[test]
fn changed_bytes_are_noticed() {
    let disk = Disk::from(vec![]);
    let s = Store::open_with_backend(disk.clone(), NET, GEN, opts()).unwrap();
    for h in 1..=5 {
        s.append(&block(h)).unwrap();
    }
    drop(s);
    let good = disk.after_power_loss();
    let needle = b"block 3block 3";
    let mut hit = 0;
    let mut bad = good.clone();
    for i in 0..good.len() - needle.len() {
        if &good[i..i + needle.len()] == needle {
            bad[i] = b'B';
            hit += 1;
        }
    }
    assert!(hit > 0);
    match Store::open_with_backend(Disk::from(bad), NET, GEN, opts()) {
        Err(StoreError::Corrupt(_)) => {}
        Err(e) => panic!("wrong error {e}"),
        Ok(_) => panic!("damage was not noticed"),
    }
}

/// A block that is nothing but largest transactions, with the
/// signatures of a full validator set, is stored, found, backed up and
/// restored whole.
#[test]
fn the_largest_transactions_in_the_largest_block() {
    use bhram_core::{params::*, Commit, Decode, Encode, GenesisHash, Payload, Tx};
    let module = |body: usize| {
        let kind = *MODULE_KINDS.start();
        let p = Payload::Module { kind, body: vec![0xab; body] };
        Tx::new(GenesisHash::ZERO, p, vec![], vec![], bhram_core::Amount::ZERO, 0).to_bytes()
    };
    let around = module(0).len();
    let largest = module(MAX_TX_BYTES - around);
    assert_eq!(largest.len(), MAX_TX_BYTES);
    Tx::from_bytes(&largest).unwrap();
    assert!(Tx::from_bytes(&module(MAX_TX_BYTES - around + 1)).is_err());

    let mut b = block(1);
    b.block = largest.iter().copied().cycle().take(MAX_BLOCK_BYTES).collect();
    b.commit = Some(vec![3; <Commit as Decode>::MAX_BYTES]);
    b.items = vec![tx(id(2, 1)), tx(id(3, 1))];
    let dir = tempfile::tempdir().unwrap();
    let s = open(&dir.path().join("a"));
    s.append(&b).unwrap();
    drop(s);
    let s = open(&dir.path().join("a"));
    let got = s.block(1).unwrap().unwrap();
    assert!(got.block == b.block && got.commit == b.commit);
    let file = dir.path().join("backup");
    s.export(&file).unwrap();
    let mut seen = 0;
    read_archive(&file, NET, GEN, |x| {
        seen += 1;
        assert!(x.block == b.block && x.commit == b.commit);
        Ok(())
    })
    .unwrap();
    assert_eq!(seen, 1);
}
