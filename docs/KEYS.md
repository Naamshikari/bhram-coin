# Keys, backup key, recovery, leader chains and the emergency lock

Written by `core`. Code: `keys.rs`, `backup.rs`, `chain.rs`, `canary.rs` and `tx.rs` in `crates/bhram-core`. The rules that need state (waits, tallies, when the lock applies) belong to the ledger and are written here so that both sides build the same thing.

## Who signs with what
| Key | Classical | Post-quantum | Backup (hash-based) |
|---|---|---|---|
| Wallet | Ed25519 | ML-DSA-87 (category 5) | SLH-DSA-SHA2-256s (category 5) |
| Validator | Ed25519 | ML-DSA-65 (category 3), keeps votes small | SLH-DSA-SHA2-256s |

All come from the same 24 words, each through its own domain tag.

    normal       = H("normal-keys", ed25519, ml_dsa)
    owner        = H("owner", normal, H("backup-key", backup public key))
    validator id = H("validator", normal, H("backup-key", backup public key))

A normal signature shows both normal public keys and the 32-byte hash of the backup key. The backup public key (64 bytes) and its signature (29,792 bytes) appear only when the backup key acts.

**The SLH-DSA crate (`slh-dsa` 0.2.0, RustCrypto) has not been audited**, as its own README says. What we have instead: it gives the official NIST ACVP results for SLH-DSA-SHA2-256s (`tests/nist.rs`), and a second, independent crate (`fips205` 0.5.0) accepts the signatures it makes. ML-DSA (`ml-dsa` 0.1.3) passes the NIST vectors for 65 and 87 in the same test. Ed25519 is `ed25519-dalek` 3.0.0.

### Device keys: a key without a backup
`KeyPair::device` makes a key that lives in one device and dies with it (one offline note, a phone's chip, a keeper). In place of the backup hash it carries a fixed marker, the hash of a name under a domain tag of its own, for which nobody can show a key. So no recovery can name it, it can do nothing under the emergency lock, and `PublicKeys::has_backup` says so. It is never the same key as the normal one of the same seed. It is quick to make because the SLH-DSA key is the slow part. It is not for wallets: who loses the seed loses what it owns.

## Everything signed ends
A signature that never ends can be kept and used later, when nobody means it any more: Drift lost $285 million in April 2026 to approvals signed a week before.

| Signed | Ends | Where |
|---|---|---|
| Transaction of every kind, recovery, backup, private and joint ones included | `valid_until_ms`: required, at most 24 hours after the block that takes it (`MAX_TX_LIFE_MS`) | `Tx::check_expiry`, asked by the ledger for every transaction |
| Own payments of the wallet | 1 hour | `LIFE_MS` |
| Payment out of a shared note, call signed on several devices | 23 hours, so that a device an hour behind still agrees | `JOINT_LIFE_MS` |
| Validator's own notice (leader chain, catch-up) | 1 to 2 hours | `NOTICE_LIFE_MS` |
| Vote for the emergency lock | with its transaction; it counts only in the epoch of its `at_ms` | ledger, `emergency.rs` |
| Proposal, prevote, precommit, "I stand here" | one height and round | the digest names both |
| Answer to a starting validator | one question | its nonce is random and secret until asked |
| Offline invitation, and the hello that answers it | 10 minutes | `MAX_WINDOW_MS` |
| Offline hop, claim of a note | the note's life of 30 minutes or 6 hours, claim 24 hours more | `Params::deadline` |
| Nearby answer | one question | nonce |
| Evidence about a phone's chip | 30 days | `attest_ms` |
| Island payment and keeper's vote | the note's own two times, at most 10 days | lock record |
| Keeper's yes to a newcomer | 7 days | `APPROVAL_MS` |

**One clock: block time.** All ends of transactions are compared with `time_ms` of the block, never with a device's clock and never in blocks, whose pace differs forty times between a busy and an idle chain. Block times strictly grow (`check_time`), so once a final block is later than the end, no block can take the transaction any more: that is a proof, not a guess, and wallets call a payment dead only on such a block. A wallet restored from its words therefore waits 24 hours of block time and no longer.

*Can validators bend it?* A new block is only voted for if it is at most 2 s ahead of the voters' own clocks and at most 10 s behind, 10 s more with every failed round, and always later than the block before. With fewer than a third cheating, time can thus not run ahead. After many failed rounds a cheating leader can stamp a block some minutes too early and still take a payment whose hour has passed on the wall clock. Nobody is hurt by that as long as "dead" means "a final block is later than its end", which is the rule above.

*After a long halt* the first new block is later than everything signed before it, so those payments are refused, not lost: the wallet sees that block, frees the money and signs again (`after_a_long_halt_the_wallet_signs_again`). Until such a block exists it calls nothing dead. It does not sign the new payment by itself; the person sends it again.

*What the ledger cannot see:* when something was signed. A signature for a day far ahead is refused now and good on that day. BHRAM's wallets sign for a day at most and refuse to add a signature to anything longer; a person tricked into using other software is not protected. The only full remedy is to name a recent block in every transaction, a change of format that is not made here.

Without an end, on purpose: proof of a double vote, of an opened canary, of two verifiers that disagree, of a copied note. Nobody signs these as permission; they are true for ever and give no right over anybody's coins. Payment requests and the local API carry no signature. A recovery that has entered the chain is not a signature waiting to be used: it takes effect after 7 days or is cancelled.

## Recovery
1. `Recover` (kind 10) names the wallet by showing `normal` and the backup public key, and names a new owner. The backup key signs the whole transaction. The new owner signs too, so a mistyped address cannot be the target. It spends plain notes of the same wallet, only to pay a fee of at most 0.1 BHRAM; the rest goes back to that wallet.
2. The ledger keeps one entry per wallet: the new owner, and when it takes effect (`RECOVERY_WAIT_MS`, 7 days after its block). It refuses a second entry for the same wallet, and a new owner that has an entry itself, so there can be no circle.
3. Until then the normal keys work as before and can send `CancelRecovery` (kind 11).
4. Afterwards the new owner holds every right of the old one: notes, refunds, budgets, multi_key seats, bonds, stakes. The gate takes a function `heir` for this. The old normal keys open nothing.

What the backup key does and does not protect:
- It helps when the normal keys were lost or damaged and the words were not.
- It does not help when the 24 words are stolen: they give every key.
- Against a break of Ed25519 and ML-DSA together, the recovery alone does not help, because whoever broke both can also spend at once or cancel. The emergency lock below is for that case.
- Someone who breaks only the backup key can start a recovery, and the owner has 7 days to cancel. Wallets must show a waiting recovery loudly.

## Leader chains (the lottery's own randomness)
Replaces the Ristretto VRF, which a quantum computer breaks.

- A validator derives chain `number` from its 24 words (own domain, plus `number` and `first_height`) and registers the end `x_0` with its bond, its key rotation, or `RegisterChain` (kind 12, signed by the validator key alone, no notes, no fee).
- One chain covers `CHAIN_LEN` = 2^20 heights: `first_height` to `first_height + 2^20 - 1`, about 12 days at one block a second.
- The leader of height `h` puts the element for `h` in `header.reveal`. Each element is the hash of the next one, and every hash step names the validator, the chain number, its first height and the position, so no element is valid in any other place.
- The ledger keeps the last checked `ChainPoint` (position and value) per validator, and checks a reveal by hashing it back to that point: one hash per height since that validator's last reveal, usually about the number of validators. Each step is one SHA3-256 block.
- One check covers at most `CHAIN_MAX_GAP` = 2^16 heights. A validator that leads less often keeps its chain usable with `ChainCatchUp` (kind 16): the element for a height already passed, signed by the validator key alone. It shows nothing about later heights. The node sends one when its gap passes half the limit.
- Measured on this 2-CPU machine at load 20 (release build, `tests/chain.rs`, `worst_case_check`): a full check of 2^16 hashes 277 ms; the slowest reveal 0.4 ms; making a chain of 2^20 elements 4.7 s. The first version allowed 2^20 hashes in one check, which took 5.4 s here and was too slow.
- The node keeps every 1,024th element (32 KiB per chain) and makes any element with at most 1,023 hashes. Making a chain takes about a second. A node restored from a backup shows exactly the values it would have shown: they follow from the words, the numbers and the height alone.

Ledger rules (agreed with `ledger`):
- A chain counts only from the first block whose time is at least two days after the block that registered it, and only for its own heights. Chain numbers count up per validator; a number used before is refused.
- A validator without a valid chain for the height cannot lead; it can still vote. A leader picked without a chain is skipped like a failed round.
- The node registers its next chain by itself when the current one has about a third of its heights left, and warns its operator when it cannot (no fee needed, but a block must include it).

### Compared with the VRF
| | Ristretto VRF (removed) | Leader chain |
|---|---|---|
| Safe against quantum computers | no: discrete logarithm | yes, hashes only |
| Bytes in the header | 96 | 32 |
| Cost to check | one VRF check | one hash per height since the leader's last reveal; 2^16 at most (277 ms measured under heavy load) |
| Registration | once | every 2^20 heights, at least two days ahead |
| Values a leader can choose from | one per height | one per height |
| Value shown in a failed round | known, but worthless at any other height | the same: tied to its height |
| What it does not fix | the last leaders can withhold a block and so trade their value for the next one | the same |

First version and why it was changed: when the position was the count of a leader's own blocks, a value shown in a failed round stayed that leader's next value and was known in advance. A cheater who disturbed honest leaders before the daily draw then knew the honest values in advance and could choose by withholding its own blocks. In a simulation with 30 % cheating weight that disturbs all first rounds for 150 blocks, the cheater had on average 2.3 such choices, 12 at the 99th percentile, against 0.4 and 3 with the VRF. With the height as the position this attack is gone; I found no other way in which the chain is weaker than the VRF.

## Emergency lock
For one case only: Ed25519 and ML-DSA are broken in practice, so normal signatures can be forged. From the lock on, only the hash-based backup keys can authorise.

### Trigger A: canaries
A canary is a public key whose secret nobody knows, made by a public rule anyone can recheck (`canary.rs`; the vectors list them).
- **Ed25519**: hash to a point, multiply by the cofactor. Nobody knows its discrete logarithm, so a signature under it proves that discrete logarithms can be taken. That is exactly what Shor's algorithm does, so this canary is close to the real threat.
- **ML-DSA 44, 65 and 87** (several per set): a public matrix seed and a `t1` filled by hashing. Such a key almost surely has **no short secret at all**. A signature therefore needs a forgery that works without a secret, a break of the hardness of finding short solutions (SelfTargetMSIS). **A break that recovers secret keys from real public keys (MLWE) does not open these canaries**, and that is the more likely kind of break. ML-DSA-44 is the early warning: it should fall first.
- What would also catch an MLWE break, **specified, not built**: ceremony canaries. Several independent people each commit to and then publish a share `t_i = A·s1_i + s2_i`; the canary is their sum. Its secret is the sum of all secrets, and it stays unknown as long as one participant destroyed theirs. The commit-first order stops the last participant from choosing a share that cancels the others. This needs real people and a checker for the sum, so it waits for the owner to name participants.
- What no canary can catch: a breaker who keeps quiet and steals. The canary works only if someone prefers the reward or the break is published.

Claims: `CanaryClaim` (kind 13) carries the canary, a claimant and the canary's signature over `H("canary/claim", scheme, index, claimant)`. No notes, no fee, no other signer. Because the signature names the claimant, a copy taken from the network is worth nothing to anybody else, so no separate commit step is needed. The ledger pays the first valid claim per canary from the insurance pool.
- Any opened canary: public warning and the reward. No lock.
- Ed25519 canary **and** an ML-DSA-87 canary opened: lock from the next block.

### Trigger B: validators
`EmergencyVote` (kind 14): one validator, signing alone, asks for the lock from the first block at or after `at_ms`. The ledger counts the weight of distinct current validators voting for the same `at_ms`; more than 2/3 of the bonded weight (of all bonds, not of the day's drawn seats), and `at_ms` at least 24 hours and at most 30 days after the vote. Votes count within one epoch; then they lapse. `at_ms` 0 takes the own vote of this epoch back, once, and only while the lock is not decided. A validator votes with `bhram validator lock-vote` (and `lock-withdraw`) or on the validator page of the app. **In a network's first epoch nobody can vote:** weights are settled at the first epoch boundary, so until then every weight is 0. Trigger A needs no weight and works from block 1. The same vote can bring a set lock forward, never put it off. The lock cannot be undone on chain; only a new release ends it.

The ledger names a time rather than a height, because heights do not measure time (60-second heartbeats).

**Trigger B is worthless if validator signatures are already forgeable**: then votes, commits and the lock itself can be forged. It is for the window in which a break is announced but not yet in hand.

### What the lock does
- Accepted: `Recover` (waiting ones take effect at once, new ones without a wait, `CancelRecovery` refused), `BackupTransfer` (kind 15: plain notes of one wallet, and of wallets recovered to it, spent with its backup key, only under the lock), `CanaryClaim`, and module transactions that do not rest on normal signatures.
- Refused: every spend, bond, stake or vote that rests on normal wallet signatures; `Evidence` (it could be forged to frame validators); proofs of a copy, and claims that rest on a signature alone.
- It never freezes, moves, creates or assigns coins, and it cannot name a wallet: it only changes which signatures count.

### Open points, answered
- **Validators' own keys**: consensus keeps its keys, because there is nothing else to vote with. If those are broken too, the chain cannot protect itself. The way out is a release that names a height and switches votes to the validators' backup keys, whose hashes are already in every validator id. Expected cost: 29,792 bytes per vote, so far fewer blocks.
- **Private notes**: they are authorised by STARK proofs over hashes, not by Ed25519 or ML-DSA, so spends inside the pool go on. Shielding from public notes needs normal signatures and stops. Unshielding to public addresses goes on; those notes are then spendable by their owners' backup keys. Confirmed by the private worker: pool transfer (33) and unshield (34) have no inputs and no signers, and rest only on knowledge of the spend key inside the STARK (BLAKE3); shield (32) stops. "Rests only on the proof" also means that a mistake in the circuit or the proof library is not covered by the lock. The circuit has had no outside review; the turnstile bounds such damage to the pool's balance.
- **Offline, island and self-naming notes**: a payment also shows a secret under a hash (a rung of the ladder, the opening of the seal, the opening of the self-naming note). Under the lock that secret, not the signature, lets the receiver be shown and paid within the normal claim time (docs/OFFLINE.md, docs/ISLAND.md, docs/SELFNAME.md); without it a forged signature is worth nothing. Nothing goes back to a payer for whom two receivers are shown. Bonds and what nobody claimed go back as always; an offline deposit is sent home unsigned by anybody (`Withdraw`, kind 45), to its owner's address or that of the wallet it was recovered to, less the smallest fee, and bonds of self-naming notes the same way (kind 74). This rule is new and not yet approved by the owner. The node tells of the first vote or opened canary (`lock_notice` in `/v1/status`, the log and `bhram status`), and the app then opens its window, claims everything it holds and asks its owner to go online.
- **Wallets that return years later**: their notes stay where they are. `Recover` or `BackupTransfer` with the backup key works at any time; there is no deadline.

### Not covered
- **Locked notes** (timelock, hashlock, multi_key, allowance), validators' bonds and stakes have no backup path: they stay where they are until a new release gives them one. Nothing is lost, but it cannot be moved under the lock.
- The lock rests on the backup keys. If SLH-DSA (SHA-2) breaks as well, nothing on chain is left that is safe.
- The emergency switch of a new release is outside this document.
