//! What the surrounding app must provide. The browser, the desktop app and
//! the phone differ only here.

/// The wallet, the wrong-password counter, this device's own offline cash,
/// its island payments, and the journal of its island keeper. The last
/// three must never be copied to another device.
#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Slot { Wallet, Guard, Phone, Island, Keeper }

/// What must be on disk for a replacement to go ahead.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Expect { Anything, Nothing, Digest([u8; 32]) }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Swap { Done, Conflict }

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StorageError(pub String);

/// SHA3-256 of the stored bytes; what `Expect::Digest` compares.
pub fn digest(bytes: &[u8]) -> [u8; 32] {
    use sha3::Digest;
    sha3::Sha3_256::digest(bytes).into()
}

#[allow(async_fn_in_trait)]
pub trait Storage {
    async fn load(&self, slot: Slot) -> core::result::Result<Option<Vec<u8>>, StorageError>;
    /// Compare and replace as one step: afterwards either the old or the new
    /// content is there, whole. `Done` means it will survive a power cut.
    async fn swap(&self, slot: Slot, expect: Expect, new: &[u8])
        -> core::result::Result<Swap, StorageError>;
    /// A number in a place that no backup, folder sync or system restore
    /// touches: memory of the TPM or secure element. Any number before the
    /// first `set_mark`. None: this device has no such place, and then it
    /// cannot be an island keeper: an older copy of its journal would sign a
    /// second time.
    async fn mark(&self) -> core::result::Result<Option<u64>, StorageError> { Ok(None) }
    async fn set_mark(&self, _n: u64) -> core::result::Result<(), StorageError> {
        Err(StorageError("this device has no place that a restore does not touch".into()))
    }
}

pub trait Clock { fn now_ms(&self) -> u64; }

/// The connection to a node. Any failure to get a complete answer is
/// `Unreachable`; the request may or may not have arrived.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Unreachable;
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Reply { pub status: u16, pub body: Vec<u8> }

#[allow(async_fn_in_trait)]
pub trait Node {
    async fn get(&self, path: &str) -> core::result::Result<Reply, Unreachable>;
    async fn post(&self, path: &str, json: &str) -> core::result::Result<Reply, Unreachable>;
    /// The program there is this person's own. Only then are its sentences
    /// shown; of anybody else's node only the code of an error is.
    fn own(&self) -> bool { false }
}

/// Files in one directory, for desktop and command line.
#[cfg(not(target_arch = "wasm32"))]
pub mod files {
    use super::*;
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Read, Write};
    use std::path::PathBuf;

    /// A place for [`Storage::mark`].
    pub trait Mark: Send {
        fn get(&self) -> core::result::Result<u64, StorageError>;
        fn set(&self, n: u64) -> core::result::Result<(), StorageError>;
    }
    /// The computer's security chip.
    impl Mark for bhram_counter::Counter {
        fn get(&self) -> core::result::Result<u64, StorageError> {
            bhram_counter::Counter::get(self).map_err(|e| StorageError(e.to_string()))
        }
        fn set(&self, n: u64) -> core::result::Result<(), StorageError> {
            bhram_counter::Counter::set(self, n).map_err(|e| StorageError(e.to_string()))
        }
    }
    /// A file in a place that the person keeps out of every backup.
    pub struct MarkFile(pub PathBuf);
    impl Mark for MarkFile {
        fn get(&self) -> core::result::Result<u64, StorageError> {
            match fs::read_to_string(&self.0) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(0),
                Err(e) => Err(StorageError(e.to_string())),
                // Damaged is not zero.
                Ok(t) => t.trim().parse().map_err(|_| StorageError("the counter file is damaged".into())),
            }
        }
        fn set(&self, n: u64) -> core::result::Result<(), StorageError> {
            let write = |p: &PathBuf| {
                let tmp = p.with_extension("new");
                let mut f = Files::private(&tmp)?;
                f.write_all(n.to_string().as_bytes())?;
                f.sync_all()?;
                drop(f);
                fs::rename(&tmp, p)?;
                #[cfg(unix)]
                if let Some(d) = p.parent().filter(|d| !d.as_os_str().is_empty()) { File::open(d)?.sync_all()?; }
                Ok::<_, io::Error>(())
            };
            write(&self.0).map_err(|e| StorageError(e.to_string()))
        }
    }

    /// The counter's file beside the wallet; only says where in the chip.
    const COUNTER: &str = "keeper-counter.json";

    pub struct Files { dir: PathBuf, mark: Box<dyn Mark> }

    impl Files {
        pub fn new(dir: impl Into<PathBuf>) -> Self {
            let dir = dir.into();
            let mark = Box::new(bhram_counter::Counter::new(dir.join(COUNTER)));
            Self { dir, mark }
        }
        /// Count somewhere else than in the security chip.
        pub fn with_mark(mut self, mark: Box<dyn Mark>) -> Self { self.mark = mark; self }
        pub fn wallet_path(&self) -> PathBuf { self.path(Slot::Wallet) }
        fn path(&self, slot: Slot) -> PathBuf {
            self.dir.join(match slot { Slot::Wallet => "wallet.bhram", Slot::Guard => "guard.json", Slot::Phone => "phone.bhram",
                Slot::Island => "island.bhram", Slot::Keeper => "keeper.bhram" })
        }
        fn read(&self, slot: Slot) -> io::Result<Option<Vec<u8>>> {
            match File::open(self.path(slot)) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e),
                Ok(f) => {
                    let max = crate::vault::MAX_FILE_BYTES as u64;
                    let mut v = Vec::new();
                    f.take(max.saturating_add(1)).read_to_end(&mut v)?;
                    if v.len() as u64 > max { return Err(io::Error::other("file too large")); }
                    Ok(Some(v))
                }
            }
        }
        fn private(path: &std::path::Path) -> io::Result<File> {
            let mut o = OpenOptions::new();
            o.write(true).create(true).truncate(true);
            #[cfg(unix)]
            { use std::os::unix::fs::OpenOptionsExt; o.mode(0o600); }
            o.open(path)
        }
        fn replace(&self, slot: Slot, expect: Expect, new: &[u8]) -> io::Result<Swap> {
            fs::create_dir_all(&self.dir)?;
            // Released when the file closes, also if the process dies.
            let lock = Self::private(&self.dir.join("lock"))?;
            lock.lock()?;
            let current = self.read(slot)?;
            let matches = match expect {
                Expect::Anything => true,
                Expect::Nothing => current.is_none(),
                Expect::Digest(d) => current.as_deref().map(digest) == Some(d),
            };
            if !matches { return Ok(Swap::Conflict); }
            let path = self.path(slot);
            let tmp = path.with_extension("new");
            let mut f = Self::private(&tmp)?;
            f.write_all(new)?;
            f.sync_all()?;
            drop(f);
            fs::rename(&tmp, &path)?;
            #[cfg(unix)]
            File::open(&self.dir)?.sync_all()?;
            Ok(Swap::Done)
        }
    }

    impl Storage for Files {
        async fn load(&self, slot: Slot) -> core::result::Result<Option<Vec<u8>>, StorageError> {
            self.read(slot).map_err(|e| StorageError(e.to_string()))
        }
        async fn swap(&self, slot: Slot, expect: Expect, new: &[u8])
            -> core::result::Result<Swap, StorageError> {
            self.replace(slot, expect, new).map_err(|e| StorageError(e.to_string()))
        }
        async fn mark(&self) -> core::result::Result<Option<u64>, StorageError> { self.mark.get().map(Some) }
        async fn set_mark(&self, n: u64) -> core::result::Result<(), StorageError> { self.mark.set(n) }
    }

    pub struct SystemClock;
    impl Clock for SystemClock {
        fn now_ms(&self) -> u64 {
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .ok().and_then(|d| u64::try_from(d.as_millis()).ok()).unwrap_or(0)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use pollster::block_on;

        #[test]
        fn compare_and_replace() {
            let d = tempfile::tempdir().unwrap();
            let f = Files::new(d.path().join("w"));
            let swap = |e, b: &[u8]| block_on(f.swap(Slot::Wallet, e, b)).unwrap();
            assert_eq!(block_on(f.load(Slot::Wallet)).unwrap(), None);
            assert_eq!(swap(Expect::Digest(digest(b"a")), b"b"), Swap::Conflict);
            assert_eq!(swap(Expect::Nothing, b"a"), Swap::Done);
            assert_eq!(swap(Expect::Nothing, b"b"), Swap::Conflict);
            assert_eq!(swap(Expect::Digest(digest(b"a")), b"c"), Swap::Done);
            assert_eq!(block_on(f.load(Slot::Wallet)).unwrap().as_deref(), Some(&b"c"[..]));
            // A leftover half-written file from a power cut is ignored.
            std::fs::write(f.wallet_path().with_extension("new"), b"half").unwrap();
            assert_eq!(block_on(f.load(Slot::Wallet)).unwrap().as_deref(), Some(&b"c"[..]));
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(f.wallet_path()).unwrap().permissions().mode() & 0o777, 0o600);
            }
        }

        #[test]
        fn many_writers_one_winner() {
            let d = tempfile::tempdir().unwrap();
            let dir = d.path().to_path_buf();
            block_on(Files::new(&dir).swap(Slot::Wallet, Expect::Nothing, b"start")).unwrap();
            let wins: usize = std::thread::scope(|s| (0..8u8).map(|i| {
                let dir = dir.clone();
                s.spawn(move || {
                    let r = block_on(Files::new(dir).swap(Slot::Wallet,
                        Expect::Digest(digest(b"start")), &[i; 1000])).unwrap();
                    usize::from(r == Swap::Done)
                })
            }).collect::<Vec<_>>().into_iter().map(|h| h.join().unwrap()).sum());
            assert_eq!(wins, 1);
        }
    }
}

