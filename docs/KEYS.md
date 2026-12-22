# Keys, the backup key and recovery

Written by `core`. The code is `keys.rs`, `backup.rs`, `lottery.rs` and `tx.rs` in `crates/bhram-core`.

## Who signs with what
| Key | Classical | Post-quantum | Extra |
|---|---|---|---|
| Wallet | Ed25519 | ML-DSA-87 (category 5) | commits to a backup key, SLH-DSA-SHA2-256s (category 5) |
| Validator | Ed25519 | ML-DSA-65 (category 3) | lottery key: Ristretto VRF, classical only |

All of them come from the same 24 words, each through its own domain tag.

    normal  = H("normal-keys", ed25519, ml_dsa)
    owner   = H("owner", normal, H("backup-key", backup public key))
    validator id = H("validator", normal)

A normal payment shows both normal public keys and the 32-byte hash of the backup key. The backup public key (64 bytes) and its signature (29,792 bytes) appear only in a recovery.

## Recovery
1. `Recover` names the wallet by showing `normal` and the backup public key, and names a new owner. The backup key signs all of it. The new owner signs too, so a mistyped address cannot be the target. It spends plain notes of the same wallet, only for a fee of at most 0.1 BHRAM; the rest goes back to that wallet.
2. The ledger keeps one entry per wallet: new owner, and the time it takes effect (`RECOVERY_WAIT_MS`, 7 days, after its block). It refuses a second entry for the same wallet, and refuses a new owner that has an entry itself, so there can be no circle.
3. Until then the normal keys work as before and can send `CancelRecovery`.
4. Afterwards the new owner holds every right of the old one: notes, refunds, budgets, multi_key seats, bonds, stakes. The gate takes a function `heir` for this. The old normal keys open nothing.

## What the backup key does and does not protect
- It protects against a break of Ed25519 and ML-DSA together, because it rests on SHA-2 alone. But whoever has broken both can also spend at once or cancel a recovery. So against that attack only the emergency switch below helps, not the 7-day recovery.
- It helps when the normal keys were lost or damaged and the words were not.
- It does not help when the 24 words are stolen: they give all keys.
- Someone who breaks only the backup key can start a recovery, and the owner has 7 days to cancel. A wallet must therefore show a waiting recovery loudly.

## Emergency switch: specified, NOT built
Purpose: a public, credible break of Ed25519 and ML-DSA together.

- Decision: a transaction carrying signatures of at least 2/3 of the bonded weight, naming the first block from which it applies, at least 24 hours ahead. If validator signatures themselves can be forged, no vote can be trusted. The switch then has to come as a new program release that names a block height, which every node operator installs by choice.
- Effect from that block: `Transfer` and every other spend by normal keys is refused, `CancelRecovery` is refused, waiting recoveries take effect at once (the backup key signed them), and so does every new `Recover`. The new owner must be of a new key type that the same release defines.
- Limits: it can only change which signatures are accepted. It cannot move, freeze, create or assign any coin, and cannot name a wallet. It cannot be used for one wallet alone.
- Open points: how validators change their own keys at that moment, how private notes and offline notes are covered, and how wallets that never come back are treated (proposal: their notes stay where they are, spendable by the backup key at any later time).

It needs its own review and the owner's yes before anyone builds it.
