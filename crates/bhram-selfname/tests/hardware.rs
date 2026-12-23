//! Which devices get a bond. The TPM is swtpm's (made by
//! bhram-offline/tests/data/make-tpm-test-data.py), the Android chains are
//! made up, the Apple object is a real one of another app.
use bhram_core::hash::from_hex;
use bhram_core::{Decode, Encode, GenesisHash, OwnerCommit};
use bhram_ledger::module::ModuleVersion;
use bhram_offline::attest::android::AndroidApp;
use bhram_offline::attest::apple::AppleApp;
use bhram_offline::attest::tpm::{TpmEvidence, TpmMakers};
use bhram_offline::attest::{x509, ChipSettings};
use bhram_selfname::hardware::*;
use bhram_selfname::SelfName;
use std::collections::BTreeSet;

const NOW: u64 = 1_900_000_000_000;
fn table(text: &str, name: &str) -> Vec<u8> {
    let row = text
        .lines()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix(' '));
    from_hex(row.unwrap(), 9999).unwrap()
}
fn tpm(row: &str) -> Vec<u8> {
    table(
        include_str!("../../bhram-offline/tests/data/tpm-emulated.txt"),
        row,
    )
}
fn android(row: &str) -> Vec<u8> {
    table(
        include_str!("../../bhram-offline/tests/data/android-made-up.txt"),
        row,
    )
}
fn all_on() -> Hardware {
    let root = x509::Cert::parse(&tpm("root")).unwrap();
    Hardware {
        phones: ChipSettings {
            apple: Some(AppleApp {
                app_id: "TEAM.org.bhram.wallet".into(),
                development: false,
            }),
            android: Some(AndroidApp {
                package: "org.bhram.wallet".into(),
                signers: BTreeSet::from([[0x22; 32]]),
                min_version: 5,
                min_patch: 202_501,
                revoked: BTreeSet::new(),
                revoked_as_of_ms: NOW - 1,
            }),
        },
        tpm: Some(TpmMakers {
            roots: BTreeSet::from([x509::pin(&root.spki().unwrap())]),
            makers: BTreeSet::from([*b"INTC"]),
        }),
    }
}
fn about() -> Subject {
    Subject {
        genesis: GenesisHash([1; 32]),
        owner: OwnerCommit([2; 32]),
        bond: [3; 32],
        epoch: 5,
        now_ms: NOW,
    }
}
fn evidence() -> [Evidence; 3] {
    [
        Evidence::Tpm(TpmEvidence {
            chain: vec![tpm("ak-ecc"), tpm("root")],
            index: tpm("bond.index"),
            attest: tpm("bond.attest"),
            signature: tpm("bond.signature"),
        }),
        Evidence::Android {
            chain: vec![android("one-use"), android("mid"), android("root")],
        },
        Evidence::Apple {
            attestation: vec![0; 40],
        },
    ]
}

#[test]
fn a_tpm_speaks_for_one_owner_one_bond_and_two_epochs() {
    let (h, a) = (all_on(), about());
    let [e, ..] = evidence();
    h.check(&a, &e).unwrap();
    h.check(&Subject { epoch: 6, ..a }, &e).unwrap();
    for other in [
        Subject { epoch: 4, ..a },
        Subject { epoch: 7, ..a },
        Subject {
            owner: OwnerCommit([9; 32]),
            ..a
        },
        Subject { bond: [9; 32], ..a },
        Subject {
            genesis: GenesisHash([9; 32]),
            ..a
        },
    ] {
        let why = h.check(&other, &e).unwrap_err().to_string();
        assert!(why.contains("something else"), "{why}");
    }
}

#[test]
fn nothing_is_switched_on_by_default_and_the_genesis_binds_what_is() {
    let off = Hardware::default();
    for e in evidence() {
        let why = off.check(&about(), &e).unwrap_err().to_string();
        assert!(why.contains("not switched on"), "{why}");
        assert_eq!(Evidence::from_bytes(&e.to_bytes()).unwrap(), e);
    }
    let on = all_on();
    assert_eq!(Hardware::from_bytes(&on.to_bytes()).unwrap(), on);
    let v = |h: &Hardware| ModuleVersion::of(&SelfName::new(h.clone()));
    assert!(v(&off).params.is_empty());
    assert_ne!(v(&on), v(&off));
    let mut fewer = on.clone();
    fewer.tpm.as_mut().unwrap().makers.clear();
    assert_ne!(v(&on), v(&fewer));
}

/// Phones reach the check of their own maker's root and no further here:
/// nobody can sign as Google or Apple. The rules behind it are tested in
/// bhram-offline.
#[test]
fn phones_answer_to_their_makers_roots() {
    let [_, android, apple] = evidence();
    let why = |e: &Evidence| all_on().check(&about(), e).unwrap_err().to_string();
    assert!(why(&android).contains("unknown root"));
    assert!(why(&apple).contains("not an App Attest object"));
}
