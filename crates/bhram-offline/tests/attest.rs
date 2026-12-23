//! Chip evidence. The Apple case is a real production attestation of
//! somebody else's app, published with the npm package node-app-attest
//! (MIT). The Android cases: one published chain under Google's software
//! root (webauthn-rs test data), which must be refused, and made-up
//! chains (see data/make-android-test-chains.py). The TPM cases: three real
//! Windows computers (test data of py_webauthn, BSD), the vector of the
//! WebAuthn standard, and statements of an emulated TPM about NV indexes
//! (data/make-tpm-test-data.py).
use bhram_core::hash::from_hex;
use bhram_core::{Decode, Encode};
use bhram_offline::attest::{
    android, android::AndroidApp, apple::AppleApp, tpm, tpm::TpmEvidence, tpm::TpmMakers, x509, Attestor, ChipSettings, Evidence, Subject,
};
use bhram_offline::testbed::SoftChip;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

fn b64(s: &str) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' | b'-' => 62,
        _ => 63,
    };
    let (mut out, mut acc, mut bits) = (vec![], 0u32, 0);
    for c in s.trim().bytes().filter(|c| *c != b'=') {
        acc = acc << 6 | u32::from(val(c));
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

/// March 2024, when the sample was made.
const THEN: u64 = 1_709_290_000_000;

#[test]
fn a_real_app_attest_object_passes_and_any_change_fails() {
    let data = include_str!("data/apple-production.txt");
    let mut lines = data.lines();
    let object = b64(lines.next().unwrap());
    let hash: [u8; 32] = Sha256::digest(b64(lines.next().unwrap())).into();
    let key_id = b64(lines.next().unwrap());
    let app = AppleApp {
        app_id: "V8H6LQ9448.io.uebelacker.AppAttestExample".into(),
        development: false,
    };
    let key = app.verify(&object, &hash, THEN).unwrap();
    assert_eq!(Sha256::digest(&key).as_slice(), key_id);
    // Other app, other challenge, other time.
    let other = AppleApp {
        app_id: "V8H6LQ9448.org.bhram.wallet".into(),
        development: false,
    };
    assert!(other.verify(&object, &hash, THEN).is_err());
    assert!(app.verify(&object, &[0; 32], THEN).is_err());
    assert!(app.verify(&object, &hash, 1_600_000_000_000).is_err());
    assert!(
        app.verify(&object, &hash, 1_800_000_000_000).is_err(),
        "expired"
    );
    // The receipt is for Apple's fraud service and not covered; every
    // other byte is.
    let receipt = object.windows(7).position(|w| w == b"receipt").unwrap();
    let auth = object.windows(8).position(|w| w == b"authData").unwrap();
    let mut survived = 0;
    for i in (0..object.len())
        .filter(|i| *i < receipt || *i >= auth)
        .step_by(3)
    {
        let mut o = object.clone();
        o[i] ^= 1;
        survived += usize::from(app.verify(&o, &hash, THEN).is_ok_and(|k| k == key));
    }
    assert_eq!(survived, 0);
    // Through the whole check the hop key is part of what was attested.
    let chip = SoftChip::new(1).key();
    assert!(app.check(&object, &chip, &[1; 32], THEN).is_err());
}

fn lines() -> Vec<(String, Vec<u8>)> {
    include_str!("data/android-made-up.txt")
        .lines()
        .map(|l| {
            let (n, h) = l.split_once(' ').unwrap();
            (n.to_string(), from_hex(h, 9999).unwrap())
        })
        .collect()
}
fn get(n: &str) -> Vec<u8> {
    lines().into_iter().find(|(x, _)| x == n).unwrap().1
}
const NOW: u64 = 1_900_000_000_000;
fn app() -> AndroidApp {
    AndroidApp {
        package: "org.bhram.wallet".into(),
        signers: BTreeSet::from([[0x22; 32]]),
        min_version: 5,
        min_patch: 202_501,
        revoked: BTreeSet::new(),
        revoked_as_of_ms: NOW - 1,
    }
}

#[test]
fn android_rules_on_made_up_chains() {
    let roots = [x509::pin(
        &x509::Cert::parse(&get("root")).unwrap().spki().unwrap(),
    )];
    let try_with = |app: &AndroidApp, chain: &[&str], roots: &[[u8; 32]]| {
        let chain: Vec<Vec<u8>> = chain.iter().map(|n| get(n)).collect();
        app.check_with_roots(&chain, &[0x11; 32], NOW, roots)
    };
    try_with(&app(), &["good", "mid", "root"], &roots).unwrap();
    for bad in [
        "software",
        "software-attested",
        "unlocked",
        "yellow",
        "imported",
        "decrypts-too",
        "other-app",
        "repackaged",
        "old-version",
        "old-patch",
        "other-challenge",
    ] {
        let e = try_with(&app(), &[bad, "mid", "root"], &roots).unwrap_err();
        println!("{bad}: {e}");
        assert_ne!(
            e.to_string(),
            "certificate chain refused",
            "{bad} fails for its own reason"
        );
    }
    // A key that works once, and the hardware says so.
    let once = |name: &str, challenge: u8| {
        let chain = [get(name), get("mid"), get("root")];
        app().check_one_use(&chain, &[challenge; 32], NOW, &roots)
    };
    once("one-use", 0x11).unwrap();
    assert!(once("one-use", 0x12).is_err());
    for no in ["good", "two-uses", "one-use-in-software"] {
        let e = once(no, 0x11).unwrap_err().to_string();
        assert!(e.contains("does not limit"), "{no}: {e}");
    }
    assert!(once("unlocked", 0x11).is_err());
    // Chain tricks.
    for chain in [
        &["by-notca", "notca", "root"][..],
        &["extended", "good", "mid", "root"],
        &["good", "root"],
        &["good"],
        &["mid", "good", "root"],
        &["good", "mid", "root", "root", "root", "root", "root"],
    ] {
        assert!(try_with(&app(), chain, &roots).is_err(), "{chain:?}");
    }
    // Google's pinned roots do not vouch for our made-up root.
    assert!(try_with(
        &app(),
        &["good", "mid", "root"],
        &android::google_roots().unwrap()
    )
    .is_err());
    // Revoked, or a list nobody refreshed.
    let mut a = app();
    a.revoked
        .insert(x509::Cert::parse(&get("mid")).unwrap().serial_hex());
    assert!(try_with(&a, &["good", "mid", "root"], &roots).is_err());
    let mut a = app();
    a.revoked_as_of_ms = NOW - 8 * 24 * 3_600_000;
    assert!(try_with(&a, &["good", "mid", "root"], &roots).is_err());
}

#[test]
fn a_published_software_attestation_is_understood_and_refused() {
    let data = include_str!("data/android-software-root.txt");
    let object = b64(data.lines().next().unwrap());
    // {fmt, attStmt: {alg, sig, x5c}, authData}
    let mut d = minicbor::Decoder::new(&object);
    let mut chain: Vec<Vec<u8>> = vec![];
    d.map().unwrap();
    assert_eq!(
        (d.str().unwrap(), d.str().unwrap(), d.str().unwrap()),
        ("fmt", "android-key", "attStmt")
    );
    for _ in 0..d.map().unwrap().unwrap() {
        if d.str().unwrap() == "x5c" {
            for _ in 0..d.array().unwrap().unwrap() {
                chain.push(d.bytes().unwrap().to_vec());
            }
        } else {
            d.skip().unwrap();
        }
    }
    let leaf = x509::Cert::parse(&chain[0]).unwrap();
    let ext = leaf.extension("1.3.6.1.4.1.11129.2.1.17").unwrap();
    let says = android::describe(ext.as_bytes()).unwrap();
    println!("{says:?}");
    assert_eq!(says.attestation_level, 0, "made in software, and says so");
    assert!(says.software.application.is_some() || says.hardware.application.is_some());
    let then = 1_738_810_009_000;
    let a = AndroidApp {
        revoked_as_of_ms: then,
        ..app()
    };
    let e = a.check(&chain, &[0; 32], then).unwrap_err();
    assert!(e.to_string().contains("unknown root"), "{e}");
}

#[test]
fn evidence_encoding() {
    for e in [
        Evidence::Apple {
            attestation: vec![1, 2, 3],
            key: SoftChip::new(1).key(),
        },
        Evidence::Android {
            chain: vec![vec![1], vec![], vec![2; 3000]],
        },
    ] {
        assert_eq!(Evidence::from_bytes(&e.to_bytes()).unwrap(), e);
    }
}

#[test]
fn chip_settings_switch_each_family_and_bind_the_genesis() {
    use bhram_core::{GenesisHash, OwnerCommit};
    use bhram_ledger::module::ModuleVersion;
    use bhram_offline::module::Offline;
    let apple = AppleApp {
        app_id: "TEAM.org.bhram.wallet".into(),
        development: false,
    };
    let off = ChipSettings::default();
    let on = ChipSettings {
        apple: Some(apple.clone()),
        android: None,
    };
    let mut a = app();
    a.revoked = BTreeSet::from(["1f".to_string(), "a0".to_string()]);
    let both = ChipSettings {
        apple: Some(apple),
        android: Some(a),
    };
    for s in [&off, &on, &both] {
        assert_eq!(&ChipSettings::from_bytes(&s.to_bytes()).unwrap(), s);
    }
    let v = |s: &ChipSettings| ModuleVersion::of(&Offline::new(s.clone()));
    assert!(v(&off).params.is_empty());
    assert_ne!(v(&on), v(&off));
    assert_ne!(v(&on), v(&both));
    // Switched off, and switched on with evidence for somebody else.
    let about = Subject {
        genesis: GenesisHash([1; 32]),
        owner: OwnerCommit([2; 32]),
        device: OwnerCommit([3; 32]),
        epoch: 5,
        now_ms: THEN,
    };
    let data = include_str!("data/apple-production.txt");
    let e = Evidence::Apple {
        attestation: b64(data.lines().next().unwrap()),
        key: SoftChip::post_quantum(1).key(),
    };
    assert!(off
        .check(&about, &e)
        .unwrap_err()
        .to_string()
        .contains("not switched on"));
    let theirs = ChipSettings {
        apple: Some(AppleApp {
            app_id: "V8H6LQ9448.io.uebelacker.AppAttestExample".into(),
            development: false,
        }),
        android: None,
    };
    assert!(theirs
        .check(&about, &e)
        .unwrap_err()
        .to_string()
        .contains("something else"));
    let e = Evidence::Android {
        chain: vec![get("good"), get("mid"), get("root")],
    };
    assert!(on
        .check(&about, &e)
        .unwrap_err()
        .to_string()
        .contains("not switched on"));
    let about = Subject {
        now_ms: NOW,
        ..about
    };
    assert!(both
        .check(&about, &e)
        .unwrap_err()
        .to_string()
        .contains("unknown root"));
}

fn table(text: &str, name: &str) -> Vec<u8> {
    let row = text
        .lines()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix(' '));
    from_hex(row.unwrap(), 9999).unwrap()
}
fn pinned(cert: &[u8]) -> [u8; 32] {
    x509::pin(&x509::Cert::parse(cert).unwrap().spki().unwrap())
}
const TPM: &str = include_str!("data/tpm-emulated.txt");
fn makers() -> TpmMakers {
    TpmMakers {
        roots: BTreeSet::from([pinned(&table(TPM, "root"))]),
        makers: BTreeSet::from([*b"INTC", *b"AMD\0"]),
    }
}
fn statement(row: &str, ak: &str) -> TpmEvidence {
    let part = |p: &str| table(TPM, &format!("{row}.{p}"));
    TpmEvidence {
        chain: vec![table(TPM, ak), table(TPM, "root")],
        index: part("index"),
        attest: part("attest"),
        signature: part("signature"),
    }
}

#[test]
fn a_tpm_vouches_for_an_index_that_lasts_and_nothing_else() {
    let (asked, m) = ([0x11; 32], makers());
    let why = |e: &TpmEvidence| m.check(e, &asked, NOW).unwrap_err().to_string();
    let good = statement("good", "ak-rsa");
    m.check(&good, &asked, NOW).unwrap();
    m.check(&statement("good-ecc", "ak-ecc"), &asked, NOW)
        .unwrap();
    // Indexes that forget, count, or are too short.
    for row in ["orderly", "stclear", "short", "counter"] {
        let e = why(&statement(row, "ak-rsa"));
        assert!(e.contains("cannot guard"), "{row}: {e}");
    }
    let e = why(&statement("other-challenge", "ak-rsa"));
    assert!(e.contains("something else"), "{e}");
    // A forgetful index shown with the description of a good one.
    let mut swapped = statement("orderly", "ak-rsa");
    swapped.index = good.index.clone();
    assert!(why(&swapped).contains("another index"));
    // A virtual machine's TPM, a certificate for another purpose, a key of
    // another chip, an unknown root.
    assert!(why(&statement("good", "ak-virtual")).contains("no TPM of a maker"));
    assert!(why(&statement("good", "ak-no-use")).contains("not the certificate"));
    assert!(why(&statement("good", "ak-ecc")).contains("not signed by its key"));
    assert!(why(&statement("good-ecc", "ak-rsa")).contains("unknown signature"));
    let other = TpmMakers {
        roots: BTreeSet::from([[1; 32]]),
        ..makers()
    };
    assert!(other.check(&good, &asked, NOW).is_err());
    let nobody = TpmMakers {
        makers: BTreeSet::new(),
        ..makers()
    };
    assert!(nobody.check(&good, &asked, NOW).is_err());
    // Every byte counts, and none makes it panic.
    for part in 0..3 {
        let changed = |f: &dyn Fn(&mut Vec<u8>)| {
            let mut e = good.clone();
            f(match part {
                0 => &mut e.index,
                1 => &mut e.attest,
                _ => &mut e.signature,
            });
            m.check(&e, &asked, NOW)
        };
        let len = [&good.index, &good.attest, &good.signature][part].len();
        for n in 0..len {
            assert!(changed(&|v| v[n] ^= 1).is_err(), "part {part} byte {n}");
            assert!(changed(&|v| v.truncate(n)).is_err());
        }
        assert!(changed(&|v| v.push(0)).is_err());
    }
    let all = [&good, &statement("good-ecc", "ak-ecc")];
    for e in all {
        assert_eq!(&TpmEvidence::from_bytes(&e.to_bytes()).unwrap(), e);
    }
    assert_eq!(TpmMakers::from_bytes(&m.to_bytes()).unwrap(), m);
}

/// Real chips: their certificates and statements are understood. Windows
/// Hello signs over SHA-1, and about a key, not an index, so none of them
/// would do for a bond.
#[test]
fn real_windows_computers_are_understood() {
    let then = 1_640_000_000_000; // December 2021
    let rows: Vec<Vec<Vec<u8>>> = include_str!("data/tpm-windows.txt")
        .lines()
        .map(|l| l.split(' ').map(|h| from_hex(h, 9999).unwrap()).collect())
        .collect();
    assert_eq!(rows.len(), 3);
    for (row, maker) in rows.iter().zip([b"INTC", b"NTC\0", b"STM "]) {
        let chain = row[..2].to_vec();
        // The files end at Microsoft's intermediate; its root is not there.
        let m = TpmMakers {
            roots: BTreeSet::from([pinned(&chain[1])]),
            makers: BTreeSet::from([*maker]),
        };
        let ak = m.attestation_key(&chain, then).unwrap();
        let other = TpmMakers {
            makers: BTreeSet::from([*b"MSFT"]),
            ..m
        };
        assert!(other.attestation_key(&chain, then).is_err());
        let a = tpm::Attest::parse(&row[2]).unwrap();
        assert_eq!(a.kind, 0x8017, "about a key");
        assert_eq!(a.extra.len(), 20, "a SHA-1 hash");
        // 0x0014 RSASSA, 0x0004 SHA-1, length, signature.
        let sig = [&[0, 0x14, 0, 4, 1, 0], row[3].as_slice()].concat();
        let e = tpm::said_by(&ak, &row[2], &sig).unwrap_err().to_string();
        assert!(e.contains("SHA-256"), "{e}");
    }
}

#[test]
fn the_vectors_of_the_webauthn_standard() {
    let w3c = include_str!("data/w3c-vectors.txt");
    let get = |n: &str| table(w3c, n);
    let root = x509::Cert::parse(&get("root")).unwrap();
    let pin = pinned(&get("root"));
    // What both formats sign or name: the hash of what the browser saw.
    let seen = |who: &str| -> [u8; 32] { Sha256::digest(get(&format!("{who}-client"))).into() };

    // TPM: a statement about a key, signed by a P-256 key over SHA-256.
    let ak = x509::Cert::parse(&get("tpm-cert")).unwrap();
    let info = get("tpm-info");
    let der = p256::ecdsa::Signature::from_der(&get("tpm-sig")).unwrap();
    let (x, y) = der.split_bytes();
    let sig = [&[0, 0x18, 0, 0x0b, 0, 32], &x[..], &[0, 32], &y[..]].concat();
    let a = tpm::said_by(&ak, &info, &sig).unwrap();
    let extra: [u8; 32] = Sha256::new()
        .chain_update(get("tpm-auth"))
        .chain_update(seen("tpm"))
        .finalize()
        .into();
    assert_eq!((a.kind, a.extra), (0x8017, &extra[..]));
    let m = TpmMakers {
        roots: BTreeSet::from([pin]),
        makers: BTreeSet::from([[0, 0, 0, 0]]),
    };
    let e = TpmEvidence {
        chain: vec![get("tpm-cert"), get("root")],
        index: vec![],
        attest: info,
        signature: sig,
    };
    let e = m.check(&e, &extra, NOW).unwrap_err().to_string();
    println!("{e}");
    assert!(e.contains("not about an NV index"), "{e}");

    // Android: the description of a key.
    let leaf = x509::Cert::parse(&get("android-cert")).unwrap();
    x509::check_path(&[leaf, root], &[pin], NOW).unwrap();
    let leaf = x509::Cert::parse(&get("android-cert")).unwrap();
    let ext = leaf.extension("1.3.6.1.4.1.11129.2.1.17").unwrap();
    let says = android::describe(ext.as_bytes()).unwrap();
    println!("{says:?}");
    assert_eq!(says.challenge, seen("android"));
    assert_eq!(says.hardware.uses, None);
}
