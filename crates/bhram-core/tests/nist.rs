//! The signature crates against official NIST vectors, and the backup
//! signature against a second, unrelated implementation.
use bhram_core::hash::{from_hex, sha3_256, to_hex};
use ml_dsa::{EncodedVerifyingKey, Keypair, MlDsa65, MlDsa87, MlDsaParams};
use serde_json::Value;
use slh_dsa::{Sha2_256s, SigningKey, VerifyingKey};

fn vectors() -> Value {
    serde_json::from_str(include_str!("nist-acvp.json")).unwrap()
}
fn hex(v: &Value, field: &str) -> Vec<u8> {
    from_hex(v[field].as_str().unwrap(), 1 << 20).unwrap()
}
fn list<'v>(all: &'v Value, scheme: &str, part: &str) -> &'v Vec<Value> {
    let l = all[scheme][part].as_array().unwrap();
    assert!(l.len() >= 3);
    l
}

#[test]
fn slh_dsa_sha2_256s() {
    let all = vectors();
    for t in list(&all, "slh_dsa_sha2_256s", "keygen") {
        let key = SigningKey::<Sha2_256s>::slh_keygen_internal(
            &hex(t, "skSeed"),
            &hex(t, "skPrf"),
            &hex(t, "pkSeed"),
        );
        let public: &VerifyingKey<Sha2_256s> = key.as_ref();
        assert_eq!(public.to_vec(), hex(t, "pk"), "{}", t["tc"]);
    }
    for t in list(&all, "slh_dsa_sha2_256s", "sign") {
        let key = SigningKey::<Sha2_256s>::try_from(hex(t, "sk").as_slice()).unwrap();
        let (msg, ctx) = (hex(t, "message"), hex(t, "context"));
        let sig = key.try_sign_with_context(&msg, &ctx, None).unwrap();
        assert_eq!(
            to_hex(&sha3_256(&sig.to_vec())),
            t["signature_sha3"].as_str().unwrap(),
            "{}",
            t["tc"]
        );
        let public = VerifyingKey::<Sha2_256s>::try_from(hex(t, "pk").as_slice()).unwrap();
        public.try_verify_with_context(&msg, &ctx, &sig).unwrap();
    }
}

fn ml_dsa<P: MlDsaParams>(scheme: &str) {
    let all = vectors();
    for t in list(&all, scheme, "keygen") {
        let seed: [u8; 32] = hex(t, "seed").try_into().unwrap();
        let key = ml_dsa::SigningKey::<P>::from_seed(&seed.into());
        let public = key.verifying_key().encode();
        assert_eq!(
            to_hex(&sha3_256(public.as_slice())),
            t["pk_sha3"].as_str().unwrap(),
            "{}",
            t["tc"]
        );
    }
    for t in list(&all, scheme, "verify") {
        let public = EncodedVerifyingKey::<P>::try_from(hex(t, "pk").as_slice()).unwrap();
        let public = ml_dsa::VerifyingKey::<P>::decode(&public);
        let (mut msg, ctx, sig) = (hex(t, "message"), hex(t, "context"), hex(t, "signature"));
        let sig = ml_dsa::Signature::<P>::try_from(sig.as_slice()).unwrap();
        assert!(public.verify_with_context(&msg, &ctx, &sig), "{}", t["tc"]);
        msg[0] ^= 1;
        assert!(!public.verify_with_context(&msg, &ctx, &sig), "{}", t["tc"]);
    }
}

#[test]
fn ml_dsa_87() {
    ml_dsa::<MlDsa87>("ml_dsa_87");
}

#[test]
fn ml_dsa_65() {
    ml_dsa::<MlDsa65>("ml_dsa_65");
}

/// Bytes signed by our backup key verify in the `fips205` crate.
#[test]
fn another_implementation_accepts_the_backup_signature() {
    use bhram_core::hash::tagged_hash;
    use bhram_core::{BackupKeyPair, Encode, NETWORK_ID};
    use fips205::slh_dsa_sha2_256s::PublicKey;
    use fips205::traits::{SerDes, Verifier};
    let key = BackupKeyPair::from_seed(&[1; 32], bhram_core::KeyRole::Wallet).unwrap();
    let sig = key.sign(&[7; 32]).unwrap().to_bytes();
    let sig: [u8; 29_792] = sig.try_into().unwrap();
    let public = PublicKey::try_from_bytes(key.public().0).unwrap();
    let msg = tagged_hash("sign/recovery", &[&[7; 32]]);
    assert!(public.verify(&msg, &sig, NETWORK_ID.as_bytes()));
    assert!(!public.verify(&msg, &sig, b""));
}
