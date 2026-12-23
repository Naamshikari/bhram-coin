//! Whatever bytes arrive: no crash, one encoding per value, no forgery.
use bhram_core::*;
use proptest::prelude::*;
use std::fmt::Debug;
use std::sync::OnceLock;

/// Bytes that decode must be exactly what the value encodes to.
fn canonical<T: Decode + Encode + PartialEq + Debug>(bytes: &[u8]) {
    if let Ok(v) = T::from_bytes(bytes) {
        assert_eq!(v.to_bytes(), bytes);
    }
}

fn keys() -> &'static [KeyPair] {
    static K: OnceLock<Vec<KeyPair>> = OnceLock::new();
    K.get_or_init(|| {
        (1..=2)
            .map(|n| KeyPair::from_seed(&[n; 32], KeyRole::Wallet).unwrap())
            .collect()
    })
}
const NET: GenesisHash = GenesisHash([7; 32]);

fn amount() -> impl Strategy<Value = Amount> {
    (0..=params::SUPPLY_CAP_MICRO).prop_map(|m| Amount::from_micro(m).unwrap())
}
fn commit() -> impl Strategy<Value = OwnerCommit> {
    any::<[u8; 32]>().prop_map(OwnerCommit)
}
fn lock() -> impl Strategy<Value = Lock> {
    prop_oneof![
        any::<u64>().prop_map(|unlock_at_ms| Lock::Timelock { unlock_at_ms }),
        (any::<[u8; 32]>(), commit(), any::<u64>()).prop_map(|(hash, refund_to, refund_at_ms)| {
            Lock::Hashlock {
                hash,
                refund_to,
                refund_at_ms,
            }
        }),
        (any::<u8>(), prop::collection::vec(commit(), 0..=16))
            .prop_map(|(threshold, members)| Lock::MultiKey { threshold, members }),
        (
            any::<[u64; 3]>(),
            (commit(), amount(), amount(), any::<bool>()),
            prop::option::of(any::<u64>()),
            prop::collection::vec(commit(), 0..=16),
        )
            .prop_map(
                |([period_ms, start_ms, period], who, expires_at_ms, payees)| {
                    let (spender, limit, spent, revocable) = who;
                    Lock::Allowance(Allowance {
                        spender,
                        limit,
                        period_ms,
                        start_ms,
                        expires_at_ms,
                        payees,
                        revocable,
                        period,
                        spent,
                    })
                }
            ),
    ]
}
fn unlock() -> impl Strategy<Value = Unlock> {
    prop_oneof![
        Just(Unlock::Key),
        Just(Unlock::Refund),
        Just(Unlock::Draw),
        prop::collection::vec(any::<u8>(), 1..=64).prop_map(|preimage| Unlock::Claim { preimage }),
    ]
}
fn hash32() -> impl Strategy<Value = Hash32> {
    any::<[u8; 32]>().prop_map(Hash32)
}
fn payload() -> impl Strategy<Value = Payload> {
    prop_oneof![
        Just(Payload::Transfer),
        (commit(), commit(), amount()).prop_map(|(validator, owner, amount)| Payload::Bond {
            chain: LeaderChain {
                number: 1,
                first_height: 2,
                end: Hash32([3; 32])
            },
            validator,
            owner,
            amount
        }),
        (commit(), amount()).prop_map(|(validator, amount)| Payload::Unbond { validator, amount }),
        hash32().prop_map(|id| Payload::Withdraw { id }),
        (commit(), commit()).prop_map(|(validator, new_validator)| Payload::RotateKey {
            chain: LeaderChain {
                number: 1,
                first_height: 2,
                end: Hash32([3; 32])
            },
            validator,
            new_validator
        }),
        (
            hash32(),
            any::<u64>(),
            prop::collection::vec(any::<u8>(), 0..100)
        )
            .prop_map(|(stake, epoch, answer)| Payload::DutyAnswer {
                stake,
                epoch,
                answer
            }),
        (commit(), amount()).prop_map(|(owner, amount)| Payload::Stake { owner, amount }),
        hash32().prop_map(|id| Payload::Unstake { id }),
        (hash32(), commit()).prop_map(|(stake, key)| Payload::DutyKey { stake, key }),
        (
            any::<u16>(),
            any::<u8>(),
            prop::collection::vec(any::<u8>(), 0..300),
            prop::collection::vec(hash32(), 0..20)
        )
            .prop_map(|(paper, module, statement, path)| Payload::ShowProof {
                paper,
                module,
                statement,
                path
            }),
        (
            bhram_core::params::MODULE_KINDS,
            prop::collection::vec(any::<u8>(), 0..300)
        )
            .prop_map(|(kind, body)| Payload::Module { kind, body }),
        commit().prop_map(|owner| Payload::CancelRecovery { owner }),
        (commit(), any::<u32>(), any::<u64>(), hash32()).prop_map(
            |(validator, number, first_height, end)| {
                Payload::RegisterChain {
                    validator,
                    chain: LeaderChain {
                        number,
                        first_height,
                        end,
                    },
                }
            }
        ),
        (commit(), any::<u64>())
            .prop_map(|(validator, at_ms)| Payload::EmergencyVote { validator, at_ms }),
        (0..4u8, any::<u32>(), commit()).prop_map(|(s, index, claimant)| {
            let scheme = CanaryScheme::ALL[s as usize];
            let len = [64, 2420, 3309, 4627][s as usize];
            Payload::CanaryClaim(Box::new(CanaryClaim {
                canary: Canary { scheme, index },
                claimant,
                sig: vec![s; len],
            }))
        }),
        (hash32(), any::<u8>()).prop_map(|(normal, b)| {
            Payload::BackupTransfer(Box::new(BackupAuth {
                normal,
                backup: BackupPublic([b; 64]),
                sig: BackupSig::from_bytes(&[b; 29_792]).unwrap(),
            }))
        }),
        (hash32(), commit(), any::<u8>()).prop_map(|(normal, new_owner, b)| {
            Payload::Recover(Box::new(Recovery {
                normal,
                backup: BackupPublic([b; 64]),
                new_owner,
                sig: BackupSig::from_bytes(&[b; 29_792]).unwrap(),
            }))
        }),
    ]
}
fn tx() -> impl Strategy<Value = Tx> {
    let input = (any::<[u8; 32]>(), unlock()).prop_map(|(n, unlock)| TxIn {
        note: NoteId(n),
        unlock,
    });
    let output = (amount(), commit(), prop::option::of(lock()))
        .prop_map(|(value, owner, lock)| TxOut { value, owner, lock });
    (
        payload(),
        prop::collection::vec(input, 0..5),
        prop::collection::vec(output, 0..5),
        amount(),
        any::<u64>(),
    )
        .prop_map(|(p, i, o, fee, until)| Tx::new(NET, p, i, o, fee, until))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    #[test]
    fn values_round_trip(t in tx()) {
        let bytes = t.to_bytes();
        prop_assert_eq!(&Tx::from_bytes(&bytes).unwrap(), &t);
        let _ = t.check_shape(&NET);
    }

    /// Damage a valid message anywhere: it is refused, or it is a
    /// different value with its own one encoding and its own id.
    #[test]
    fn damaged_messages(
        t in tx(),
        at in any::<prop::sample::Index>(),
        byte in any::<u8>(),
        cut in any::<prop::sample::Index>(),
    ) {
        let good = t.to_bytes();
        let mut bad = good.clone();
        let i = at.index(bad.len());
        bad[i] = byte;
        if let Ok(other) = Tx::from_bytes(&bad) {
            prop_assert_eq!(other.to_bytes(), bad.clone());
            prop_assert_eq!(other.hash() == t.hash(), bad == good);
            let _ = other.check_shape(&NET);
        }
        prop_assert!(Tx::from_bytes(&good[..cut.index(good.len())]).is_err());
    }

    #[test]
    fn junk(bytes in prop::collection::vec(any::<u8>(), 0..600)) {
        canonical::<Tx>(&bytes);
        canonical::<Block>(&bytes);
        canonical::<BlockHeader>(&bytes);
        canonical::<Vote>(&bytes);
        canonical::<Commit>(&bytes);
        canonical::<Lock>(&bytes);
        canonical::<Unlock>(&bytes);
        canonical::<Payload>(&bytes);
        canonical::<Note>(&bytes);
        canonical::<BodyProof>(&bytes);
        canonical::<TxProof>(&bytes);
        canonical::<ParentCommit>(&bytes);
        canonical::<CommitSigs>(&bytes);
        canonical::<Recovery>(&bytes);
        canonical::<LeaderChain>(&bytes);
        canonical::<ChainPoint>(&bytes);
        canonical::<CanaryClaim>(&bytes);
        canonical::<BackupAuth>(&bytes);
        canonical::<PublicKeys>(&bytes);
        let text = String::from_utf8_lossy(&bytes);
        let _ = (text.parse::<Address>(), text.parse::<Amount>(), text.parse::<TxHash>());
        let _ = Mnemonic::parse(&text);
    }

    #[test]
    fn amounts_print_and_parse(a in amount()) {
        prop_assert_eq!(a.to_string().parse::<Amount>().unwrap(), a);
    }

    #[test]
    fn addresses_print_and_parse(c in commit()) {
        prop_assert_eq!(Address(c).to_string().parse::<Address>().unwrap(), Address(c));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    /// One changed bit in the message or either signature half is fatal.
    #[test]
    fn signatures_do_not_bend(
        digest in any::<[u8; 32]>(),
        bit in 0..(32 + HybridSig::WALLET_BYTES - 1) * 8,
    ) {
        let k = &keys()[0];
        let sig = k.sign(SigPurpose::Transaction, &digest).unwrap();
        k.public().verify(SigPurpose::Transaction, &digest, &sig).unwrap();
        prop_assert!(keys()[1].public().verify(SigPurpose::Transaction, &digest, &sig).is_err());
        let mut all = digest.to_vec();
        all.extend(&sig.to_bytes()[1..]);
        all[bit / 8] ^= 1 << (bit % 8);
        let d: [u8; 32] = all[..32].try_into().unwrap();
        let s = HybridSig::from_bytes(&[&[0], &all[32..]].concat()).unwrap();
        prop_assert!(k.public().verify(SigPurpose::Transaction, &d, &s).is_err());
    }
}
