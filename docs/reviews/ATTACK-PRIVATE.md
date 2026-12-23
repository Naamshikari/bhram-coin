# Attack review of the private pool (hostile auditor), 22 Dec 2026

Scope: `docs/PRIVATE-SPEC.md`, `docs/PRIVATE-POOL.md`, every file of `crates/bhram-private/src` and `crates/bhram-verify2/src` (branch `private`, b99bb18), the ledger's module layer (`crates/bhram-ledger/src/module.rs`), the core's proof commitment (`bhram-core` `tx.rs`, `block.rs`), and on branch `money` (9905578) the node (`bhram-node/src/{shared,pool,app,node,api,events,modules}.rs`, `bhram-net` peer scoring) and the wallet (`bhram-wallet/src/{pool,wallet,node}.rs`).

Goal: forge private money, or unmask the people who use it.

Method: I read the code line by line and derived the circuit's constraints again from the AIR and from section 4 of the spec. I followed each path to the point where it ends: transaction bytes, node admission, block building, ledger, pool state, wallet. Nothing was compiled or run. This was the FAST ROUND, when only `cargo check` was allowed, and this review changes no code. The failing tests below are written out but not compiled. Each one is meant to fail on today's code and pass after the root fix.

Result in one line: **I found no way to forge money.** The serious faults are elsewhere. The stop after a dispute cannot be undone on the same chain (A1). The official wallet tells its own node who sends each private payment (A2). Several quieter leaks and two cheap denial-of-service paths follow.

Severity scale: **Critical** means money can be created or stolen. **High** means the pool's main promise is broken (privacy of the sender, or the money being usable). **Medium** means a leak or a denial of service that needs effort or luck. **Low** means hygiene, or a claim in the docs that is wrong.

---

## A1. A dispute freezes the pool's money for ever on this chain (High, design)

**Claim in PRIVATE-POOL.md:** "The stop holds for the version of the pool that caused it. The corrected program has a higher `VERSION`, and its pool runs again." It also says "Private money cannot be moved in that time, and it is not lost."

**What the code does:**

1. `bhram-ledger/src/state.rs` `check_modules` refuses to start unless every module's `ModuleVersion::of(m) == genesis.modules[i]`, and that includes `version`. The pool's `version()` is `state::VERSION`.
2. So a corrected program with `VERSION = 4` refuses to start on the chain whose genesis says 3, with "this program has other modules, versions or settings". The only alternative is a new genesis, which is a new chain without the pool's state.
3. `state::stopped` filters on `s.version == VERSION`, but on a running chain `VERSION` always equals the genesis version. The filter is dead code.
4. Keeping `VERSION = 3` and fixing the faulty verifier does not help either. A dispute is valid only if the two verifiers really disagree (`Dispute::settle`), so validity is a property of the binary, not of the protocol. Any node with the fix that replays history (from genesis, or from a checkpoint before the dispute) re-runs `settle` and gets "both verifiers give the same answer". It then refuses the historical block that holds the dispute and cannot sync past it.

**Steps:** find any proof on which the two verifiers differ, or wait for one. Send `Dispute::about(payment)`; the transaction is free and unsigned. The pool stops at every node. There is no path, on the same chain, that lets the money move again.

**Failing tests (`crates/bhram-private/src/module/tests.rs`, release only like the others there):**

```rust
/// The documented way out after a stop: a corrected program, higher VERSION, same chain.
#[test]
fn a_corrected_pool_runs_again_on_the_same_chain() {
    struct Fixed;
    impl Module for Fixed {
        fn id(&self) -> ModuleId { PrivatePool.id() }
        fn version(&self) -> u16 { crate::state::VERSION + 1 }
        fn kinds(&self) -> &[u8] { PrivatePool.kinds() }
        fn takes_proof(&self, k: u8) -> bool { PrivatePool.takes_proof(k) }
        fn quote(&self, v: &View<'_>, t: &Tx, k: u8, b: &[u8]) -> Result<Quote> { PrivatePool.quote(v, t, k, b) }
        fn apply(&self, c: &mut Cx<'_>, t: &Tx, k: u8, b: &[u8]) -> Result<()> { PrivatePool.apply(c, t, k, b) }
        fn held(&self, s: &Store) -> Result<u128> { PrivatePool.held(s) }
    }
    let g = testnet_genesis_with(&[&PrivatePool]);           // helper of this file
    assert!(Ledger::genesis_with(&g, vec![Arc::new(Fixed)]).is_ok());
    // today: Err(Genesis("this program has other modules, versions or settings"))
}

/// History with a dispute stays valid once the verifier that lied is corrected.
#[test]
fn a_block_with_a_dispute_replays_after_the_fix() {
    let (genesis, blocks) = second::lie::during(chain_with_a_dispute); // as the stop test builds it
    let mut l = Ledger::genesis_with(&genesis, all()).unwrap();
    for b in &blocks { l = l.after_block(b, Parent::Proven).expect("history must replay"); }
    // today: the dispute block fails with "both verifiers give the same answer about this proof"
}
```

**Root fix (an architecture decision, so the owner must choose; ask through the coordinator):**
- The stop must become a protocol fact, not a fact about one binary. The genesis would carry a schedule of module versions by height. A corrected pool v4 would activate at height H, decided by the validators through an upgrade notice. Blocks below H are judged by the frozen v3 code, its bug included, so replay stays exact.
- The other way is to treat history before a certified checkpoint as given and replay nothing below it.
- Until one of these exists, PRIVATE-POOL.md has to say plainly: after a stop, private money stays frozen on this chain until a coordinated upgrade that does not exist yet.

---

## A2. The official wallet tells its node who sends each private payment (High, privacy)

**What the code does (branch money, `bhram-wallet`):**
- `Wallet::sync` asks the node for the wallet's own public address: `chain.history(&address)`, `reported_notes`, `prove_notes(address)`, `positions`.
- In the same refresh, with the same `trust`, it reads the pool: `sync_pool`, then `pool_record` and `pool_feed`.
- `send` hands every payment to the same `self.chain.submit`, private ones included, and resends them on a back-off schedule.
- So one node sees a single client that names its public address A, follows the pool up to count N, and then hands in private payment T built on root R_N. The node learns "A paid T". Hiding the network address (Tor, Nym) does not help, because the client names A in the same session. The quiet first leg only hides the origin from the other nodes, not from this one.
- PRIVATE-POOL.md mentions only "the sending computer's network address". This is worse: it is the sender's identity.

**Steps:** run a public node and log, per client connection or IP, the `/v1/address/{A}/…` requests and each `POST` of a pool transaction. Every transfer or unshield made by the official wallet through that node is then attributed to its public address.

**Failing test (`bhram-wallet/tests/payments.rs`, with the recording fake node those tests already use):**

```rust
#[tokio::test]
async fn the_node_that_takes_a_private_payment_never_hears_the_payers_address() {
    let (mut w, node) = wallet_with_private_money().await;    // existing helpers
    w.refresh().await.unwrap();
    let id = w.send(Action::PrivateSend { to: other_pool_address(), amount: 1_000_000, note: None }).await.unwrap();
    let who = node.client_that_submitted(id);                  // recorder: client id per request
    assert!(!node.requests_of(who).iter().any(|p| p.contains(w.info().address.as_str())));
    // today: the same client asked /v1/address/<A>/history in the same refresh
}
```

**Root fix:** private submissions travel on a transport identity of their own: another node, or a separate Tor stream with no shared cookie or connection. That identity never asks about the wallet's public address, and the feed is read on yet another one. This is wallet architecture, so ask before building it. Without it, the "who pays: hidden" cell of the table in PRIVATE-POOL.md is false against the wallet's own node.

---

## A3. The anchor root and `valid_until` fingerprint the session and the software (Medium, privacy)

- The root of a payment is `first.path.root(..)`, the frontier at the wallet's last sync. The node that served the feed knows where each client's session stopped (`after=` of its last page, then the record height). When few people use the pool, few sessions end at the same count. The root of a later payment then points to the session that synced to it, and with A2 that session named its address. Through Tor without A2, the root still links the payment to that sync session.
- `valid_until` is public, and the offset differs by program: the app uses `base + 240` (`LIFE_BLOCKS`), `Terms::at` uses `+1,440`, and `bhram devnet --check` uses `+2,000`. Inclusion height minus `valid_until` shows which program made the payment and the height of the chain when the user drafted it, to the block.
- The fee is the same for every wallet (`MIN_POOL_FEE_MICRO`), which is good.

**Failing test (`bhram-private/tests/pool.rs`):**

```rust
#[test]
fn every_builder_uses_the_one_expiry_rule() {
    let tip = 123_457;
    let app = bhram_wallet_valid_until(tip);       // base + LIFE_BLOCKS
    let lib = Terms::at(net(), fee(), tip).valid_until;
    assert_eq!(app, lib);                          // today 123_697 != 124_897
    assert_eq!(lib % 64, 0, "rounded, so the draft height is not shown");
}
```

**Root fix:**
- The spec should state one rule for every wallet: `valid_until = round_up(tip, 64) + 1,440`, and only `Terms::at` makes Terms (see A5).
- The anchor should be the root at the newest block whose height is a multiple of 16, not the wallet's own sync point. The wallet syncs to that boundary before paying; the ring already keeps every block-end root.

---

## A4. Pool payments that spend the same nullifier wait side by side; junk proofs cost nodes CPU for free (Medium, denial of service)

1. `bhram-node/src/pool.rs` refuses conflicts only through `by_note`, which lists public inputs. Transfers and unshields have none, so any number of valid payments spending the same private note are accepted together and relayed to every peer.
   - Attack: one note and about 400 proofs (around 10 minutes of processor time) at a fee rate above ordinary payments, roughly 1.6 BHRAM each, fill the 64 MiB waiting room.
   - Every public payment is then refused with `Full`. The attacker pays exactly one fee, because only one of the 400 can be mined.
   - `became_final` drops waiting payments only for `late || spent (public notes) || stopped`, so the conflicting rest stays until the next block build refuses it.
2. In `bhram-node/src/node.rs`, a peer's transaction that fails with `Taken::Refused` costs the peer nothing; only `Broken` (core decode errors) lowers its score. A pool payment or dispute with a junk proof is unsigned and free. Each one costs every receiving node a ledger clone plus both verifiers, about 20 to 60 ms.
   - No honest node relays a proof that fails, because every node verifies before it relays. `BadProof` can therefore not be an honest race.
   - The same holds for `POST /v1/tx` on a public API.

**Failing tests:**

```rust
// bhram-node/src/pool.rs
#[test]
fn two_private_payments_of_one_note_do_not_both_wait() {
    let mut p = Pool::default();
    let (a, b) = pool_txs_sharing_nullifier();   // two TRANSFER bodies with nullifier n in place 0
    assert_eq!(p.add(a, false), Ok(Added::New));
    assert_eq!(p.add(b, false), Err(Refusal::Conflict));   // today Ok(Added::New)
}
// bhram-node, network test
#[test]
fn a_peer_that_relays_a_false_proof_loses_score() {
    let (node, peer) = two_nodes();
    let mut t = valid_transfer(); t.proof = ModuleProof::Raw(vec![1; 1000]);
    peer.send_tx(&t);
    assert!(node.score_of(peer.id()) < 0);                 // today unchanged
}
```

**Root fix:**
- The waiting room keys conflicts on "what a payment uses up": public note ids, plus for pool kinds both nullifiers, taken from `bhram_private::body::parse`, in one map.
- `became_final` also drops payments with a nullifier that `state::is_spent` reports.
- `take` returns a kind of refusal. `BadProof`, `Disagreement` aside, counts as `Offence::Invalid` against the peer and as a rate-limit strike for an API client.

---

## A5. "Link or wait" has a hole: a post-dated earlier payment (Low to Medium, money, the user's own)

`PoolWallet::spend` and `shield` accept any `Terms { valid_until }` other than 0, because `Terms` has public fields and the library never learns the tip. The ledger bounds only the height of the block that includes a payment (`valid_until ≤ height + 1,440`), not how far ahead the payment was signed.

**Steps:**
1. Before the loss, the old wallet makes payment L with `valid_until = 100,000` while the tip is 100. L can be mined at any height from 98,560 to 100,000.
2. The words are restored at tip 110, so `restored_at(110)` sets `hold = 1,550`.
3. From tip 1,551 the new wallet pays the same debt with other notes; `spend` allows it.
4. Much later L becomes includable and is mined. The debt has been paid twice.

**Failing test (`bhram-private/tests/pool.rs`):**

```rust
#[test]
fn a_payment_cannot_be_post_dated() {
    let (w, key) = funded_wallet();
    let terms = Terms { network: net(), fee: fee(), valid_until: 100_000 };
    assert!(w.transfer(&key, &terms, &to(), amount(1), &one_note(&w), &[7; 32]).is_err());
    // today Ok: the payment waits ~98,000 blocks and then defeats restored_at
}
```

**Root fix:** `Terms` gets private fields and is built only by `Terms::at(network, fee, tip)`. `spend` takes the tip and refuses `valid_until > tip + MAX_VALIDITY`. The hold check becomes `tip > hold` (see A6).

---

## A6. The wait after a restore lasts up to 2,640 blocks, not "at most 1,440, a day or less" (Low, wrong claim)

The check is `valid_until - 1,440 > hold`, where `hold = tip_restored + 1,440`. The app signs with `valid_until = base + 240`, so it may pay only once `base > tip_restored + 2,640`. When blocks are idle (one a minute) that is 44 hours. The rule is safe, but it is longer than PRIVATE-POOL.md and the doc comment of `PoolWallet::new` state.

**Failing test:**

```rust
#[test]
fn the_app_waits_no_longer_than_documented() {
    let mut w = PoolWallet::new(view()); w.restored_at(1_000);
    let tip = 1_000 + MAX_VALIDITY + 1;
    let terms = Terms { network: net(), fee: fee(), valid_until: tip + 240 };
    assert!(w.unshield(&key(), &terms, outs(), &notes(&w), &[1; 32]).is_ok()); // today refused
}
```

**Root fix:** compare the tip, not `valid_until`. A payment made when the tip is above `hold` cannot be mined at or below `hold`, because no block takes a payment before it exists. Pass the tip in, as in A5.

---

## A7. An address can be swapped without it being noticed (Low, griefing and leak)

`PoolAddress` is the owner tag plus the KEM and X25519 public keys, followed by an 8-byte unkeyed checksum. Nothing binds the owner tag to the encryption keys.

**Steps:** whoever sits between payee and payer (a chat relay, a QR page) replaces both encryption keys with their own and recomputes the checksum. The payer pays a note that the real owner can spend but never finds; the swapper can read it but not spend it. The amount leaks, and the money is effectively lost. With 2,517 characters, nobody compares addresses by eye.

**Failing test (`bhram-private/tests/pool.rs`):**

```rust
#[test]
fn an_address_with_someone_elses_encryption_keys_is_refused() {
    let mut forged = victim().address();
    let thief = thief().address();
    forged.kem = thief.kem.clone(); forged.x25519 = thief.x25519;   // crate-visible in the test
    assert!(forged.to_string().parse::<PoolAddress>().is_err());   // today Ok
}
```

**Root fix:** the owner tag cannot be checked by a payer (that needs `ask`). Two options:
- carry an Ed25519/ML-DSA signature by the wallet's public key over the address bytes;
- show a short fingerprint `tagged("pool-address-print", address)` that both sides compare.

The first changes the address format, so it needs the owner's decision.

---

## A8. Dust can make a victim's wallet unusable (Low, denial of service)

- `PoolWallet::choose` searches pairs in O(n²) (`for a … skip(i+1).find(..)`) when no single note is enough.
- `MAX_SAVED_NOTES = 2^20` means a bigger wallet is refused on load, so the wallet rescans from the first payment every time it starts.
- Anyone who knows an address can send notes of 1 micro-BHRAM; each costs the sender the 0.01 fee, which is nothing on the test network.
- With about 100,000 notes one `choose` makes about 5·10^9 comparisons. Spending tells the sender nothing (nullifiers stay unlinked), so this is denial of service, not tagging.

**Failing test:**

```rust
#[test]
fn choosing_among_many_small_notes_is_fast() {
    let w = wallet_with_dust(100_000);        // via apply_compact of public deposits to own owner
    let t = std::time::Instant::now();
    let _ = w.choose(Amount::from_micro(150_001).unwrap(), &BTreeSet::new());
    assert!(t.elapsed() < std::time::Duration::from_millis(200));
}
```

**Root fix:** two pointers over the sorted list, O(n log n). Notes below the pool fee get a soft limit with oldest-first merging; their count, not the pool's size, bounds the save.

---

## A9. Both verifiers are checked for agreement in release builds only (Low, consensus risk not tested)

- `src/module/tests.rs` is `cfg(all(test, not(debug_assertions)))`, and the agreement corpus (`tests/vectors.rs`, 8,099 damaged proofs) runs with `--release`.
- Plonky3 contains `debug_assert!`s. A node built in debug (overflow checks are on in both profiles, which is good) could panic, and so refuse, where release accepts.
- That would split debug-built nodes from release-built ones on a payment, and make a dispute valid on one kind of build only.
- Nothing stops a debug node from running. There is a `compile_error!` for `panic = "unwind"`, but none for `debug_assertions`.

**Root fix:** in `module.rs` add `#[cfg(all(debug_assertions, not(test)))] compile_error!("a node with the private pool must be built without debug assertions")`, or run the whole agreement corpus in both profiles in CI. The same applies to 32-bit targets: `verify2` compares lengths as u64, which is correct. The Plonky3 side reads `usize` through postcard, which refuses on 32-bit where 64-bit gives HEIGHT; both still refuse, so only reasons differ there. That is fine today, but it is untested.

---

## A10. `deposit_public` is a write path into the tree that nothing uses (Low, owner's standard)

- `state::deposit_public`, `Compact::public`/`as_public` and the wallet branch that opens public deposits are called only by tests.
- No other module can call it in practice: `Cx` gives a module only its own store, so a call from another module would write into that module's table, not the pool's.
- It is the one place where a commitment enters the tree without a proof, and its contract ("the caller must move the same value into the pool's bucket") is checked only by the epoch audit.

**Root fix:** by the standard of 22 Dec 10:07, either connect it through a ledger move that credits the pool's bucket in the same step, or remove it and its wallet branch with the tests still green.

---

## What I tried and found holding (no fault found)

**Circuit (section 4, checked against `circuit.rs` constraint by constraint):**
- BLAKE3 starting state: key, IV, counter, length 64, flags 27, in diagonal storage.
- Half-rounds: the xor recovery makes a′ and c′ 16-bit. The sum check (12) admits only t ∈ {0, 2^32}: since p ≡ 1 mod 2^16, a multiple k·p would need k ≡ 0 mod 2^16, which is out of range.
- Digest words. Links OWNER→NOTE→NULL→NODE. The nullifier key is held from OWNER to NULL.
- pos < 2^28 and equal to the weighted path bits.
- The tree number is in the nullifier and tied to the public tree. Words 10 to 15 of the nullifier block are zero.
- Dummy ⇒ value 0; the real flag is held from value to root. Value bits 49 to 63 are zero.
- Balance over the integers: |sum| < 3·2^25 < p/2 and the carry is in −2..2.

**Forgery attempts that failed:**
- a dummy with value;
- a second nullifier through pos + 2^28 or pos + p, or through another tree number;
- a leaf disguised as a node (separate keys);
- a duplicate commitment (faerie gold): each copy is paid for and has its own nullifier by position;
- a transfer of dummies only against the always-known empty root (the fee makes the balance impossible);
- a dummy that imitates someone's nullifier (needs their nk and a value-0 copy of their note);
- a viewing-key holder spending (needs `ask`).

**Ledger:**
- The order of `check`, `verify` and `apply`. The turnstile in both counts.
- Nullifiers checked again inside `apply`; the equal-nullifier rule.
- The root ring: the full root kept for ever, the window counted in blocks that changed the pool.
- The intermediate root valid only inside its block (harmless).
- Expiry against the height of the including block.
- Shield balance: inputs equal outputs + fee + deposit (`module_tx`).
- Transfer and unshield release equals outputs + fee, from the bucket.

**Core and node:**
- The block body commits to `tagged("tx-proof", bytes)`, so a relayed block cannot be malleated by swapping proofs.
- The waiting room verifies fully (`check_tx` runs both verifiers) before admission.
- The `refused` cache only holds ids that passed checks, so a copy of a payment with a broken proof cannot block the good one.
- The events feed of own payments is private and in memory only.
- Disputes are limited to 4 free per block and must carry nothing else.

**Wallet and crypto:**
- The hedged RNG uses entropy, spend key, what is paid and the transaction shell.
- The trace masks are keyed over trace and context.
- AEAD with a zero nonce under a key unique per note (fresh KEM secret).
- ML-KEM uses implicit rejection, and the commitment is checked after decryption, so there is no decryption oracle; the scanner has no network side.
- No `Debug` on any secret type.
- The feed is read whole, never "own" notes.
- Private payments are not looked up by id at the node (`absent` skips them).
- Notes worth 0 are ignored. Change is shuffled.

**Proof system:** the transcript binds the trace root, all 102 public values (context included) and every claimed value. Quotient degree: the highest constraint is col³, which gives deg Q ≤ 10,237, within 8 × 2,048 chunks. I did not re-prove FRI or the hiding layer; both verifiers follow the same spec, so a fault there would be shared, and that part has had no outside review (as PRIVATE-POOL.md says).

## What was not done

- Nothing compiled, nothing run (FAST ROUND).
- No proof or attack bytes made.
- The FRI soundness and zero-knowledge argument was not re-proved.
- Phone and WASM timing were not measured.
- `bhram-wallet` on branch money is still being written by its worker (a870a1f, 9905578, "not compiled"). It now calls `restored_at` after a restore, which I checked; the rest of that change I did not review.

## What needs the owner (through the coordinator)

- A1: an upgrade or activation rule for module versions, or another meaning for a stop.
- A2: a separate transport for private submissions in the wallet.
- A7: whether to change the address format.
- A3 and A5: one expiry and anchor rule in the spec for every wallet.
