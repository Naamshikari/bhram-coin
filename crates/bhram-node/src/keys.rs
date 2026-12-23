//! The node's own secrets: its network name key and, on a validator,
//! the voting key. Never a wallet key; nothing here can spend coins.
//!
//! The file is sealed with XChaCha20-Poly1305 under a key stretched by
//! Argon2id (64 MiB, 3 passes). The passphrase comes from the operating
//! system's key store, a file, the environment or the keyboard. There is
//! no unencrypted form and no fallback to one.
use argon2::{Algorithm, Argon2, Params, Version};
use bhram_core::{KeyPair, KeyRole};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

pub const FILE: &str = "keys.json";
const M_KIB: u32 = 64 * 1024;
const PASSES: u32 = 3;
/// A file may ask for more work than we do, within reason, never less.
const MAX_M_KIB: u32 = 512 * 1024;
const MAX_PASSES: u32 = 10;
const MIN_PASSPHRASE: usize = 10;
#[cfg(feature = "os-keystore")]
const SERVICE: &str = "bhram-node";
pub const PASSPHRASE_ENV: &str = "BHRAM_KEY_PASSPHRASE";

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("no key file at {0}; run `bhram init` first")]
    Missing(PathBuf),
    #[error("there is already a key file at {0}; it was not touched")]
    Exists(PathBuf),
    #[error("wrong passphrase, or the key file was changed")]
    WrongPassphrase,
    #[error("the key file is not readable: {0}")]
    BadFile(&'static str),
    #[error("the passphrase must have at least {MIN_PASSPHRASE} characters")]
    TooShort,
    #[error(
        "no passphrase: this computer has no key store we can use here. Give one with \
         --passphrase-file or --passphrase-stdin, or in the {PASSPHRASE_ENV} environment variable"
    )]
    NoPassphrase,
    #[error("the operating system's key store did not give the passphrase: {0}")]
    KeyStore(String),
    #[error(
        "this node has another voting key already; it was not touched. Stop the node, make \
         sure the old key is not bonded any more, and use --replace"
    )]
    HasVotingKey,
    #[error("a voting seed is 64 hexadecimal characters on one line")]
    BadSeed,
    #[error("{0}")]
    Io(String),
}
type Result<T> = std::result::Result<T, KeyError>;
fn io(e: std::io::Error) -> KeyError {
    KeyError::Io(e.to_string())
}

pub struct Secrets {
    /// Names this node on the network.
    pub node: Zeroizing<[u8; 32]>,
    /// Signs votes. Absent on a node that only follows.
    pub validator: Option<Zeroizing<[u8; 32]>>,
}
impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secrets(hidden)")
    }
}
impl Secrets {
    pub fn new(with_validator: bool) -> Result<Self> {
        Ok(Self {
            node: random()?,
            validator: with_validator.then(random).transpose()?,
        })
    }
    pub fn copy(&self) -> Self {
        Self {
            node: self.node.clone(),
            validator: self.validator.clone(),
        }
    }
    pub fn voting_key(&self) -> Result<Option<KeyPair>> {
        self.validator
            .as_ref()
            .map(|s| KeyPair::from_seed(s, KeyRole::Validator).map_err(|_| KeyError::BadFile("voting key")))
            .transpose()
    }
}
fn random<const N: usize>() -> Result<Zeroizing<[u8; N]>> {
    let mut b = Zeroizing::new([0u8; N]);
    bhram_random::fill(b.as_mut()).map_err(|e| KeyError::Io(e.to_string()))?;
    Ok(b)
}

/// How the file is unlocked. Written in the file so that starting the
/// node needs no options.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unlock {
    OsKeyStore,
    Passphrase,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    bhram_node_keys: u32,
    unlock: Unlock,
    kdf: String,
    m_kib: u32,
    passes: u32,
    salt: String,
    nonce: String,
    sealed: String,
}
impl File {
    /// Everything readable is bound to the box: changing it breaks it.
    fn header(&self) -> Vec<u8> {
        format!(
            "bhram-node-keys/{}/{:?}/{}/{}/{}/{}",
            self.bhram_node_keys, self.unlock, self.kdf, self.m_kib, self.passes, self.salt
        )
        .into_bytes()
    }
    fn cipher(&self, passphrase: &str) -> Result<XChaCha20Poly1305> {
        let ok = self.bhram_node_keys == 1
            && self.kdf == "argon2id"
            && (M_KIB..=MAX_M_KIB).contains(&self.m_kib)
            && (PASSES..=MAX_PASSES).contains(&self.passes);
        if !ok {
            return Err(KeyError::BadFile("unknown version or weak settings"));
        }
        let salt = hex::decode(&self.salt)
            .ok()
            .filter(|s| s.len() == 16)
            .ok_or(KeyError::BadFile("salt"))?;
        let params = Params::new(self.m_kib, self.passes, 1, Some(32))
            .map_err(|_| KeyError::BadFile("settings"))?;
        let mut key = Zeroizing::new([0u8; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(passphrase.as_bytes(), &salt, key.as_mut())
            .map_err(|_| KeyError::Io("not enough memory to unlock the keys (64 MiB)".into()))?;
        XChaCha20Poly1305::new_from_slice(key.as_ref()).map_err(|_| KeyError::BadFile("key"))
    }
}

/// Where the passphrase may come from when the key store is not used.
#[derive(Clone, Default)]
pub struct PassphraseSource {
    /// Already read, from standard input.
    pub given: Option<Zeroizing<String>>,
    pub file: Option<PathBuf>,
    /// Ask on the terminal when nothing else gave one.
    pub ask: bool,
}
impl PassphraseSource {
    fn read(&self, new: bool) -> Result<Zeroizing<String>> {
        if let Some(p) = &self.given {
            return Ok(p.clone());
        }
        if let Some(path) = &self.file {
            let text = Zeroizing::new(fs::read_to_string(path).map_err(io)?);
            return Ok(Zeroizing::new(text.trim_end_matches(['\r', '\n']).to_owned()));
        }
        // systemd puts `LoadCredential=` files here, readable only by
        // the service.
        if let Some(dir) = std::env::var_os("CREDENTIALS_DIRECTORY") {
            let path = Path::new(&dir).join("bhram-passphrase");
            if path.exists() {
                return Self {
                    file: Some(path),
                    ..Self::default()
                }
                .read(new);
            }
        }
        if let Ok(p) = std::env::var(PASSPHRASE_ENV) {
            return Ok(Zeroizing::new(p));
        }
        if !self.ask {
            return Err(KeyError::NoPassphrase);
        }
        let ask = |text| rpassword::prompt_password(text).map(Zeroizing::new).map_err(io);
        let one = ask("Passphrase for this node's keys: ")?;
        if new && *ask("The same again: ")? != *one {
            return Err(KeyError::Io("the two were different; nothing was saved".into()));
        }
        Ok(one)
    }
    fn is_given(&self) -> bool {
        self.given.is_some()
            || self.file.is_some()
            || std::env::var_os(PASSPHRASE_ENV).is_some()
            || std::env::var_os("CREDENTIALS_DIRECTORY").is_some()
    }
}

#[cfg(feature = "os-keystore")]
fn entry(dir: &Path) -> Result<keyring::Entry> {
    // One entry per data folder, so several nodes can live side by side.
    let dir = dir.canonicalize().map_err(io)?;
    keyring::Entry::new(SERVICE, &dir.to_string_lossy())
        .map_err(|e| KeyError::KeyStore(e.to_string()))
}
#[cfg(feature = "os-keystore")]
fn store_in_os(dir: &Path) -> Result<Zeroizing<String>> {
    let secret = Zeroizing::new(hex::encode(random::<32>()?.as_ref()));
    let e = entry(dir)?;
    let fail = |e: keyring::Error| KeyError::KeyStore(e.to_string());
    e.set_password(&secret).map_err(fail)?;
    // Trust it only after reading it back.
    if *Zeroizing::new(e.get_password().map_err(fail)?) != *secret {
        return Err(KeyError::KeyStore("it gave back something else".into()));
    }
    Ok(secret)
}
#[cfg(feature = "os-keystore")]
fn read_from_os(dir: &Path) -> Result<Zeroizing<String>> {
    entry(dir)?
        .get_password()
        .map(Zeroizing::new)
        .map_err(|e| KeyError::KeyStore(e.to_string()))
}
#[cfg(not(feature = "os-keystore"))]
fn store_in_os(_: &Path) -> Result<Zeroizing<String>> {
    Err(KeyError::KeyStore("not built in".into()))
}
#[cfg(not(feature = "os-keystore"))]
fn read_from_os(_: &Path) -> Result<Zeroizing<String>> {
    Err(KeyError::KeyStore("not built in".into()))
}

/// Make the key file. Uses the system key store unless a passphrase was
/// given or the store is not usable (then it asks for one).
pub fn create(dir: &Path, secrets: &Secrets, from: &PassphraseSource) -> Result<Unlock> {
    let path = dir.join(FILE);
    if path.exists() {
        return Err(KeyError::Exists(path));
    }
    let (unlock, pass) = if from.is_given() {
        (Unlock::Passphrase, from.read(true)?)
    } else {
        match store_in_os(dir) {
            Ok(p) => (Unlock::OsKeyStore, p),
            Err(e) => {
                tracing::debug!(error = %e, "no usable key store");
                (Unlock::Passphrase, from.read(true)?)
            }
        }
    };
    if pass.chars().count() < MIN_PASSPHRASE {
        return Err(KeyError::TooShort);
    }
    write(&path, secrets, unlock, &pass)?;
    Ok(unlock)
}

fn write(path: &Path, secrets: &Secrets, unlock: Unlock, pass: &str) -> Result<()> {
    let nonce: Zeroizing<[u8; 24]> = random()?;
    let mut file = File {
        bhram_node_keys: 1,
        unlock,
        kdf: "argon2id".into(),
        m_kib: M_KIB,
        passes: PASSES,
        salt: hex::encode(random::<16>()?.as_ref()),
        nonce: hex::encode(nonce.as_ref()),
        sealed: String::new(),
    };
    let mut plain = Zeroizing::new(Vec::with_capacity(65));
    plain.extend_from_slice(secrets.node.as_ref());
    if let Some(v) = &secrets.validator {
        plain.extend_from_slice(v.as_ref());
    }
    let sealed = file
        .cipher(pass)?
        .encrypt(
            XNonce::from_slice(nonce.as_ref()),
            Payload {
                msg: &plain,
                aad: &file.header(),
            },
        )
        .map_err(|_| KeyError::BadFile("sealing failed"))?;
    file.sealed = hex::encode(sealed);
    let json = serde_json::to_vec_pretty(&file).map_err(|_| KeyError::BadFile("format"))?;
    write_private(path, &json)
}

/// Readable by this user only, complete or absent.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let mut o = fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    // On Windows the user's profile folder is already private to them.
    let mut f = o.open(&tmp).map_err(io)?;
    f.write_all(bytes).map_err(io)?;
    f.sync_all().map_err(io)?;
    drop(f);
    fs::rename(&tmp, path).map_err(io)
}
/// Make a folder only this user can enter (N20: with the search bit).
pub fn private_dir(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn load(dir: &Path, from: &PassphraseSource) -> Result<Secrets> {
    open(dir, from).map(|(s, _, _)| s)
}

/// Give the node a voting key made elsewhere: the 32 bytes a wallet
/// derives from its 24 words, as hex. Makes the key file if there is
/// none. The same seed twice changes nothing.
pub fn import(dir: &Path, seed: &str, replace: bool, from: &PassphraseSource) -> Result<()> {
    let mut v = Zeroizing::new([0u8; 32]);
    hex::decode_to_slice(seed.trim(), v.as_mut()).map_err(|_| KeyError::BadSeed)?;
    if *v == [0; 32] {
        return Err(KeyError::BadSeed);
    }
    let path = dir.join(FILE);
    if !path.exists() {
        let mut s = Secrets::new(false)?;
        s.validator = Some(v);
        s.voting_key()?;
        return create(dir, &s, from).map(drop);
    }
    let (mut s, unlock, pass) = open(dir, from)?;
    match &s.validator {
        Some(old) if **old == *v => return Ok(()),
        Some(_) if !replace => return Err(KeyError::HasVotingKey),
        _ => {}
    }
    s.validator = Some(v);
    s.voting_key()?;
    write(&path, &s, unlock, &pass)
}

fn open(dir: &Path, from: &PassphraseSource) -> Result<(Secrets, Unlock, Zeroizing<String>)> {
    let path = dir.join(FILE);
    let bytes = match fs::read(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(KeyError::Missing(path)),
        r => r.map_err(io)?,
    };
    if bytes.len() > 16 * 1024 {
        return Err(KeyError::BadFile("too large"));
    }
    let file: File = serde_json::from_slice(&bytes).map_err(|_| KeyError::BadFile("format"))?;
    let pass = match file.unlock {
        Unlock::OsKeyStore if !from.is_given() => read_from_os(dir)?,
        _ => from.read(false)?,
    };
    let nonce = hex::decode(&file.nonce)
        .ok()
        .filter(|n| n.len() == 24)
        .ok_or(KeyError::BadFile("nonce"))?;
    let sealed = hex::decode(&file.sealed).map_err(|_| KeyError::BadFile("contents"))?;
    let plain = file
        .cipher(&pass)?
        .decrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: &sealed,
                aad: &file.header(),
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| KeyError::WrongPassphrase)?;
    let part = |r: std::ops::Range<usize>| -> Result<Zeroizing<[u8; 32]>> {
        plain
            .get(r)
            .and_then(|b| b.try_into().ok())
            .map(Zeroizing::new)
            .ok_or(KeyError::BadFile("contents"))
    };
    let secrets = Secrets {
        node: part(0..32)?,
        validator: match plain.len() {
            32 => None,
            64 => Some(part(32..64)?),
            _ => return Err(KeyError::BadFile("contents")),
        },
    };
    Ok((secrets, file.unlock, pass))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source(dir: &Path, pass: &str) -> PassphraseSource {
        let p = dir.join("pass");
        fs::write(&p, format!("{pass}\r\n")).unwrap();
        PassphraseSource {
            file: Some(p),
            ..Default::default()
        }
    }

    #[test]
    fn round_trip_wrong_passphrase_and_tampering() {
        let d = tempfile::tempdir().unwrap();
        let s = Secrets::new(true).unwrap();
        let good = source(d.path(), "correct horse battery");
        assert_eq!(create(d.path(), &s, &good).unwrap(), Unlock::Passphrase);
        let l = load(d.path(), &good).unwrap();
        assert_eq!((*l.node, l.validator.as_deref()), (*s.node, s.validator.as_deref()));
        assert!(matches!(create(d.path(), &s, &good), Err(KeyError::Exists(_))));

        let path = d.path().join(FILE);
        let text = fs::read_to_string(&path).unwrap();
        for secret in [&*s.node, &**s.validator.as_ref().unwrap()] {
            assert!(!text.contains(&hex::encode(secret)));
        }
        let bad = source(d.path(), "correct horse batterz");
        assert!(matches!(load(d.path(), &bad), Err(KeyError::WrongPassphrase)));
        let good = source(d.path(), "correct horse battery");
        for (from, to) in [
            ("\"m_kib\": 65536", "\"m_kib\": 1024"),
            ("\"m_kib\": 65536", "\"m_kib\": 4000000000"),
            ("\"m_kib\": 65536", "\"m_kib\": 65537"),
            ("\"passes\": 3", "\"passes\": 1"),
            ("\"unlock\": \"passphrase\"", "\"unlock\": \"os_key_store\""),
            ("argon2id", "none"),
        ] {
            assert!(text.contains(from), "{from}");
            fs::write(&path, text.replace(from, to)).unwrap();
            assert!(load(d.path(), &good).is_err(), "{to}");
        }
    }

    #[test]
    fn a_short_passphrase_is_refused_and_nothing_is_written() {
        let d = tempfile::tempdir().unwrap();
        let s = Secrets::new(false).unwrap();
        let r = create(d.path(), &s, &source(d.path(), "short"));
        assert!(matches!(r, Err(KeyError::TooShort)));
        assert!(!d.path().join(FILE).exists());
        assert!(matches!(
            load(d.path(), &PassphraseSource::default()),
            Err(KeyError::Missing(_))
        ));
    }

    #[test]
    fn an_imported_key_is_the_wallets_key() {
        let d = tempfile::tempdir().unwrap();
        let from = source(d.path(), "long enough words");
        let (a, b) = (hex::encode([7u8; 32]), hex::encode([8u8; 32]));
        for bad in ["", "07", &a[1..], &"zz".repeat(32), &"00".repeat(32), &format!("{a}00")] {
            assert!(matches!(import(d.path(), bad, false, &from), Err(KeyError::BadSeed)));
        }
        assert!(!d.path().join(FILE).exists());
        import(d.path(), &format!("{a}\n"), false, &from).unwrap();
        let key = || load(d.path(), &from).unwrap();
        let commit = |s: [u8; 32]| KeyPair::from_seed(&s, KeyRole::Validator).unwrap().commit();
        assert_eq!(key().voting_key().unwrap().unwrap().commit(), commit([7; 32]));
        let node = *key().node;
        import(d.path(), &a, false, &from).unwrap();
        assert!(matches!(import(d.path(), &b, false, &from), Err(KeyError::HasVotingKey)));
        import(d.path(), &b, true, &from).unwrap();
        assert_eq!(key().voting_key().unwrap().unwrap().commit(), commit([8; 32]));
        assert_eq!(*key().node, node, "the node keeps its name");
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_can_read_the_files() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("node");
        private_dir(&dir).unwrap();
        create(&dir, &Secrets::new(false).unwrap(), &source(d.path(), "long enough words")).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&dir), mode(&dir.join(FILE))), (0o700, 0o600));
    }
}
