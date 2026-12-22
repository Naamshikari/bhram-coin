//! One number that a backup, a folder sync or a system restore cannot turn
//! back: it is kept in the computer's security chip (TPM 2.0). An island
//! keeper needs it, because an older copy of its journal would sign a
//! second time and lose the bond.
//!
//! The chip holds eight bytes under a random password. The small file next
//! to the wallet says where they are and what the password is; a copy of
//! the file reads the same bytes, so restoring it changes nothing. Whoever
//! makes a new place gets a random number in it, so that no older journal
//! fits by chance.
//!
//! No chip, no counter: there is no weaker substitute. The key stores of
//! Windows, macOS and Linux are files, and a backup of the whole disk
//! brings back old ones. The chip of a virtual machine is a file as well,
//! so it is refused too.

mod chip;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

pub use chip::Chip;
use chip::Said;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Why there is no counter. Shown to a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// No security chip that this program could use.
    NoChip,
    /// The chip belongs to a virtual machine.
    Virtual,
    /// The system keeps programs of this person away from the chip.
    NotAllowed,
    /// Somebody set an owner password on the chip.
    Owned,
    /// The chip has no room, or said something unexpected.
    Chip(String),
    /// The file that says where the number is.
    File(String),
}
impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoChip => f.write_str("this computer has no security chip (TPM 2.0) that BHRAM can use, so it cannot be a keeper"),
            Self::Virtual => f.write_str("this computer's security chip is a program, as in a virtual machine, or cannot be told from one. Its memory can be turned back, so this cannot be a keeper"),
            Self::NotAllowed if cfg!(windows) => f.write_str("Windows does not let BHRAM use the security chip yet. Close BHRAM, start it once with \"Run as administrator\" and try again"),
            Self::NotAllowed => f.write_str("this computer's security chip is closed to you. An administrator can open it: add your user to the group \"tss\", then sign in again"),
            Self::Owned => f.write_str("the security chip of this computer has an owner password, so BHRAM cannot make a counter in it"),
            Self::Chip(e) => write!(f, "the security chip of this computer did not do it: {e}"),
            Self::File(e) => write!(f, "the counter's file: {e}"),
        }
    }
}
impl std::error::Error for Refused {}
pub type Result<T> = std::result::Result<T, Refused>;

/// Where the number is in the chip. Not secret from the person, but other
/// users of the computer must not be able to change it.
#[derive(Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
struct Place {
    index: u32,
    password: String,
}

type Open = Box<dyn Fn() -> Result<Box<dyn Chip>> + Send>;

pub struct Counter {
    file: PathBuf,
    open: Open,
    may_be_virtual: bool,
}

/// The owner's part of the chip's memory that programs may choose from.
const FIRST: u32 = 0x0180_0000;
const PLACES: u32 = 0x0040_0000;

impl Counter {
    /// `file` is made on first use.
    pub fn new(file: impl Into<PathBuf>) -> Self {
        Self::over(file, system)
    }
    /// With another way to the chip.
    pub fn over(file: impl Into<PathBuf>, open: impl Fn() -> Result<Box<dyn Chip>> + Send + 'static) -> Self {
        Self { file: file.into(), open: Box::new(open), may_be_virtual: false }
    }
    /// For tests only: the number of a simulated chip protects nobody.
    pub fn simulated(self) -> Self {
        Self { may_be_virtual: true, ..self }
    }

    fn chip(&self) -> Result<Box<dyn Chip>> {
        let mut c = (self.open)()?;
        if !self.may_be_virtual && !chip::is_real(chip::maker(c.as_mut())?) {
            return Err(Refused::Virtual);
        }
        Ok(c)
    }
    fn place(&self) -> Result<Option<(Place, Password)>> {
        let b = match std::fs::read(&self.file) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Refused::File(e.to_string())),
        };
        // Damaged is not missing: a new number would end the keeper.
        let bad = || Refused::File("it is damaged".into());
        let p: Place = serde_json::from_slice(&b).map_err(|_| bad())?;
        let mut w = Password([0; 32]);
        hex::decode_to_slice(&p.password, &mut w.0).map_err(|_| bad())?;
        if !(FIRST..FIRST + PLACES).contains(&p.index) {
            return Err(bad());
        }
        Ok(Some((p, w)))
    }

    /// The number now. The first time, and after the chip was cleared, a
    /// new random one is made; no journal from before fits it.
    pub fn get(&self) -> Result<u64> {
        let mut c = self.chip()?;
        let Some((p, w)) = self.place()? else { return self.make(c.as_mut()) };
        match chip::read(c.as_mut(), p.index, &w.0)? {
            Said::Done(n) => Ok(n),
            Said::Missing => self.make(c.as_mut()),
            Said::Taken | Said::Denied => Err(Refused::Chip("its counter belongs to somebody else".into())),
        }
    }

    /// When this returns, the chip has the number.
    pub fn set(&self, n: u64) -> Result<()> {
        let mut c = self.chip()?;
        let gone = || Refused::Chip("its counter is gone".into());
        let (p, w) = self.place()?.ok_or_else(gone)?;
        match chip::write(c.as_mut(), p.index, &w.0, n)? {
            Said::Done(()) => {}
            _ => return Err(gone()),
        }
        match chip::read(c.as_mut(), p.index, &w.0)? {
            Said::Done(have) if have == n => Ok(()),
            _ => Err(Refused::Chip("it kept another number".into())),
        }
    }

    fn make(&self, c: &mut dyn Chip) -> Result<u64> {
        for _ in 0..8 {
            let index = FIRST + u32::from_le_bytes(random()?) % PLACES;
            let w = Password(random()?);
            // Far above any count of signatures, far below the end.
            let n = u64::from_le_bytes(random()?) >> 16 | 1 << 40;
            let p = Place { index, password: hex::encode(w.0) };
            match chip::define(c, index, &w.0)? {
                Said::Done(()) => {}
                Said::Taken => continue,
                Said::Denied => return Err(Refused::Owned),
                Said::Missing => return Err(Refused::Chip("no such memory".into())),
            }
            let kept = match chip::write(c, index, &w.0, n) {
                Ok(Said::Done(())) => save(&self.file, &p).map_err(|e| Refused::File(e.to_string())),
                Ok(_) => Err(Refused::Chip("it did not take the first number".into())),
                Err(e) => Err(e),
            };
            if let Err(e) = kept {
                // Its memory is small: leave nothing behind.
                let _ = chip::forget(c, index);
                return Err(e);
            }
            return Ok(n);
        }
        Err(Refused::Chip("no free place found".into()))
    }
}

#[derive(Zeroize, ZeroizeOnDrop)]
struct Password([u8; 32]);

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0; N];
    getrandom::fill(&mut b).map_err(|e| Refused::Chip(e.to_string()))?;
    Ok(b)
}

fn save(path: &Path, p: &Place) -> io::Result<()> {
    let tmp = path.with_extension("new");
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(&tmp)?;
    f.write_all(&serde_json::to_vec(p)?)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)?;
    #[cfg(unix)]
    if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::File::open(d)?.sync_all()?;
    }
    Ok(())
}

fn system() -> Result<Box<dyn Chip>> {
    #[cfg(target_os = "linux")]
    return linux::open();
    #[cfg(windows)]
    return windows::open();
    // A Mac's Secure Enclave keeps keys and offers no counter; its keychain
    // is a file.
    #[cfg(not(any(target_os = "linux", windows)))]
    Err(Refused::NoChip)
}
