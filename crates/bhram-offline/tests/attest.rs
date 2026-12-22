//! Chip evidence. The Apple case is a real production attestation of
//! somebody else's app, published with the npm package node-app-attest
//! (MIT). The Android cases: one published chain under Google's software
//! root (webauthn-rs test data), which must be refused, and made-up
//! chains (see data/make-android-test-chains.py).
use bhram_core::hash::from_hex;
use bhram_core::{Decode, Encode};
use bhram_offline::attest::{
    android, android::AndroidApp, apple::AppleApp, x509, Attestor, ChipSettings, Evidence, Subject,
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
