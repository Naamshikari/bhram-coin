# Attack review of the private pool (hostile auditor), 22 Dec 2026

Scope: `docs/PRIVATE-SPEC.md`, `docs/PRIVATE-POOL.md`, every file of `crates/bhram-private/src` and `crates/bhram-verify2/src` (branch `private`, b99bb18), the ledger's module layer (`crates/bhram-ledger/src/module.rs`), the core's proof commitment (`bhram-core` `tx.rs`, `block.rs`), and on branch `money` (9905578), **only the parts that private payments pass through**, the node (`bhram-node/src/{shared,pool,app,node,api,events,modules}.rs`, `bhram-net` peer scoring) and the wallet (`bhram-wallet/src/{pool,wallet,node}.rs`).

Goal: forge private money, or unmask the people who use it.

Method: I read the two pool crates' sources in full and derived the circuit's constraints again from the AIR and from section 4 of the spec. I followed each path to the point where it ends: transaction bytes, node admission, block building, ledger, pool state, wallet. Nothing was compiled or run: first the FAST ROUND allowed only `cargo check`, and afterwards nobody had said who may compile. This review changes no code. Numbers such as costs and block counts are calculated from constants in the code, not measured. The failing tests below are written out but not compiled. Each one is meant to fail on today's code and pass after the root fix.

Result in one line: **I found no way to forge money.** The serious faults are elsewhere:
- one private note can stop nearly all payments on the chain for many blocks (A4);
- the stop after a dispute cannot be undone on the same chain (A1);
- a wallet that uses somebody else's node tells that node who sends each private payment (A2);
- a node that is catching up bans its honest neighbours because of ordinary private payments (A11).

Second pass, 22 Dec 20:15: I read the parts of `bhram-verify2` that the first draft had not covered, and checked the draft's claims against the code. Corrected: the draft said a peer pays nothing for a false proof, which was wrong (A4); A6 no longer holds for the app; A5 and A9 are smaller than stated; A2 now says whom it affects. New: the clogging in A4, A11, A12.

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

## A2. A wallet on somebody else's node tells it who sends each private payment (High for those wallets, privacy)

**Whom it affects:** every wallet connected to a node its owner does not run, which `Access::Public` exists for. With a node of one's own on the same computer, only that node learns it, and the quiet first leg then hides the origin from others. I did not establish which node each app uses by default.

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
- `valid_until` is public, and the offset differs: the app uses `base + 240` (`LIFE_BLOCKS`), and `Terms::at` uses `+1,440`. Together with the time a payment appears, this shows roughly when it was drafted and with which program.
- **It also marks restored wallets for ever.** On money (a870a1f) a private payment uses `+1,440` whenever `state.restored.is_some()`. Nothing sets `restored` back to `None`; `restore_ends` only sets `over`. So every private payment of a wallet that was once restored stands out from all others, in a crowd that is small already.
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

## A4. One private note can stop nearly all payments (High, denial of service)

Read to the end in `bhram-node/src/{pool,shared,app,node}.rs` and `Ledger::build_block`; not run.

1. `Pool::add` finds conflicts only through `by_note`, the public inputs. Transfers and unshields have none, so any number of valid payments spending **the same private note** wait side by side.
2. The waiting room holds 64 MiB, about 419 pool payments of 160 KB. They rank by fee per byte. An ordinary payment of about 5.6 KB at the minimum fee of 1,000 micro has rate 180; a pool payment passes it with a fee of 0.03 BHRAM. Then lower payments are thrown out, and new ones get `Full`.
3. Only one of the 419 can be mined, so the attacker pays **one fee, 0.03 BHRAM**. The proofs take about 10 minutes of processor time, made beforehand.
4. After that block the other 418 are dead, but `became_final` removes only what is late, stopped, or spends a spent *public* note. It never asks about nullifiers.
5. `candidates(MAX_BLOCK_BYTES)` gives a leader the best 4 MiB, about 26 dead payments, and stops there. All 26 are refused, so that leader's block carries nobody's payment. Only those 26 are then removed, and only at that leader. Every leader needs about 16 turns to get clear: roughly 16 blocks per validator, for all payments, public ones included. `valid_until` may be up to 1,440 blocks ahead, so expiry does not end it sooner.
6. Meanwhile `housekeeping` repeats up to 200 waiting payments to every peer every 10 seconds: 32 MB per peer, dead ones included.

A payer who offers a higher fee gets through; the app pays the fixed minimum for ordinary payments.

**What the first draft had wrong:** a peer that sends a false proof does pay. `node.rs` reports it as `Offence::Unhelpful` (5 points, ban after 16 to 20), and a public API limits requests per address. That path holds.

**Failing tests:**

```rust
// bhram-node/src/pool.rs
#[test]
fn two_private_payments_of_one_note_do_not_both_wait() {
    let mut p = Pool::default();
    let (a, b) = pool_txs_sharing_nullifier();   // two TRANSFER bodies with nullifier n
    assert_eq!(p.add(a, false), Ok(Added::New));
    assert_eq!(p.add(b, false), Err(Refusal::Conflict));   // today Ok(Added::New)
}
// bhram-node/src/shared.rs
#[test]
fn a_final_private_payment_clears_the_others_of_its_note() {
    let (shared, a, b, public) = node_with_two_payments_of_one_note_and_a_public_one();
    let (block, after) = block_with(&shared, &[a]);
    shared.became_final(&block, &after);
    assert!(shared.pool().get(&b.hash()).is_none());       // today still there
    assert!(shared.pool().get(&public.hash()).is_some());
}
```

**Root fix:**
- One map of "what a payment uses up": public note ids and, for pool kinds, both nullifiers (`body::parse`). `add` refuses a conflict there.
- `became_final` drops every payment with a nullifier that `state::is_spent` reports.
- `candidates` must not end at the first 4 MiB of payments that turn out dead: the builder asks for more until the block is full.
- **Trap in this fix:** a conflict is then answered with `Refused`, and `node.rs` charges the peer for any `Refused` that carries a proof. An attacker who gives payment A to half of the network and B to the other half would make honest nodes ban each other. The charge must be limited to `BadProof` first (A11).

---

## A5. "Link or wait" has a hole in the library: a post-dated earlier payment (Low, money, the user's own)

The BHRAM app is not affected: it always signs with `base + 240` or `base + 1,440`. Any other program built on `bhram-private` can fall into it.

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

## A6. After a restore the library's wait depends on `valid_until` (Low; settled for the app)

**Update:** while I was reviewing, money (a870a1f) made a restored wallet sign with `base + 1,440`, so the app waits as documented. What follows holds for the library with a shorter `valid_until`. Making it `+1,440` has the side effect described in A3. One mismatch is left: `restore_wait` tells the user that "moving your own money" works now, but `spend` refuses every private payment during the wait, also `PrivateCombine` and `PrivateOut` to oneself.

The check is `valid_until - 1,440 > hold`, where `hold = tip_restored + 1,440`. A program that signs with `valid_until = base + 240` may pay only once `base > tip_restored + 2,640`, which is 44 hours when blocks are idle. The rule is safe, but longer than PRIVATE-POOL.md and the doc comment of `PoolWallet::new` state.

**Failing test:**

```rust
#[test]
fn a_short_valid_until_waits_no_longer_than_documented() {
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
- Plonky3 has `debug_assert!`s on the verifier's path (for example `p3-fri` `verifier.rs:750`). The ones I looked at state internal order, not things a sender controls, so I know of no input that sets one off. If there were one, a debug node would refuse what a release node accepts.
- That would split debug-built nodes from the rest, and make a dispute valid on one kind of build only.
- Nothing stops a debug node from running. There is a `compile_error!` for `panic = "unwind"`, but none for `debug_assertions`.

**Root fix:** in `module.rs` add `#[cfg(all(debug_assertions, not(test)))] compile_error!("a node with the private pool must be built without debug assertions")`, or run the whole agreement corpus in both profiles in CI. The same applies to 32-bit targets: `verify2` compares lengths as u64, which is correct. The Plonky3 side reads `usize` through postcard, which refuses on 32-bit where 64-bit gives HEIGHT; both still refuse, so only reasons differ there. That is fine today, but it is untested.

---

## A10. `deposit_public` is a write path into the tree that nothing uses (Low, owner's standard)

- `state::deposit_public`, `Compact::public`/`as_public` and the wallet branch that opens public deposits are called only by tests.
- No other module can call it in practice: `Cx` gives a module only its own store, so a call from another module would write into that module's table, not the pool's.
- It is the one place where a commitment enters the tree without a proof, and its contract ("the caller must move the same value into the pool's bucket") is checked only by the epoch audit.

**Root fix:** by the standard of 22 Dec 10:07, either connect it through a ledger move that credits the pool's bucket in the same step, or remove it and its wallet branch with the tests still green.

---

## A11. A node that is behind bans its honest neighbours because of private payments (Medium to High, network)

- `node.rs` `payments` charges the sender 5 points for every `Taken::Refused` that carries a proof. The comment says "this is a race, and rare".
- It is not rare for a node that has just started or is catching up. `payments` is started without waiting for the sync, and `take` checks against the state the node has at that moment. To such a node every honest private payment has an unknown root (`UnknownRoot`), or an expiry too far ahead.
- Its neighbours repeat waiting payments every 10 seconds, and the newcomer has seen none of them, so all of them are checked and charged. After 16 to 20 the neighbour is banned for 30 minutes, **its IP address as well**.
- No attacker is needed, only about 20 private payments waiting. With the dead payments of A4 it happens on purpose: every node that starts or restarts bans the neighbours that still hold them, also when it is fully in sync (`Spent`).

**Failing test (`bhram-node`, network test):**

```rust
#[test]
fn a_node_that_is_behind_does_not_charge_honest_peers() {
    let (ahead, behind) = two_nodes_one_at_genesis();
    for t in thirty_valid_transfers_on(&ahead) { ahead.net.broadcast_tx(&t.to_bytes()).unwrap(); }
    wait();
    assert!(behind.net.peers().iter().any(|p| p.id == ahead.id()));   // today banned
}
```

**Root fix:** `take` returns why it refused, as a type and not as text. Only `BadProof` is charged: a false proof is false at every height. `UnknownRoot`, `Spent`, `Expired`, `Conflict`, `Stopped` and the expiry rule depend on the state and are never charged. `Disagreement` is not charged either. A node does not check payments before it has caught up.

---

## A12. Private payments can be crowded out cheaply, because every wallet offers the same fee (Medium, denial of service)

- A block has room for 15 pool payments (300 units, 20 each). Every official wallet pays exactly `MIN_POOL_FEE_MICRO`, and the app gives a payment 240 blocks to live.
- Whoever fills the 15 places at a fee slightly above 0.01 BHRAM comes first every time. Honest payments wait and expire. Cost: about 0.15 BHRAM per block, and 22 seconds of processor time for the proofs. In quiet times (one block a minute) one laptop is enough; at full speed about 15 cores.
- The equal fee is good for privacy, so it should not simply become free to choose.

**Failing test (`bhram-wallet/tests/payments.rs`):**

```rust
#[tokio::test]
async fn a_private_payment_can_outbid_a_full_pool() {
    let (mut w, node) = wallet_with_private_money().await;
    node.fill_pool_places_at(pool::FEE + 1);
    let p = w.prepare(Action::PrivateSend { to: other(), amount: 1, note: None }).await.unwrap();
    assert!(p.fee > pool::FEE + 1);                        // today always pool::FEE
}
```

**Root fix:** a few public fee steps (1x, 4x, 16x, 64x), and one rule for all wallets that picks the step from the fullness of the last blocks, so everyone offers the same at the same time. The fee is the owner's decision.

---

## Note on section 1a of the spec (6fdab46, one-time keys, "design, not built")

Not a fault in running code, but the text leaves out two rules its verifier would need. In kind 2 the nullifier is `t` itself, without a position:
1. it must say that `t_0` and `t_1` differ, and that each `t` is taken only once for ever, as today's rules say for nullifiers;
2. two notes paid to one tag have one nullifier, so the second is lost. SLIPS.md handles this at the payee (`TagUsed`); 1a should name it as a condition, because the position in today's nullifier is exactly what prevents it. I did not review SLIPS.md.

---

## What I tried and found holding (no fault found)

**Circuit (section 4, compared by reading with `circuit.rs` and with `bhram-verify2/src/air.rs`):**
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
- Sending again does not show the origin: once a payment is public, every node repeats it every 10 seconds, not only the first.
- Notes worth 0 are ignored. Change is shuffled.

**Proof system:** the transcript binds the trace root, all 102 public values (context included) and every claimed value. Quotient degree: the highest constraint is col³, which gives deg Q ≤ 10,237, within 8 × 2,048 chunks. In `bhram-verify2` I read transcript, trees, folding, field and quotient against sections 2, 6 and 7 and found no difference. I did not re-prove FRI or the hiding layer, and did not read Plonky3's own source beyond its assertions; both verifiers follow the same spec, so a fault there would be shared, and that part has had no outside review (as PRIVATE-POOL.md says).

## What was not done

- Nothing compiled, nothing run. The helpers named in the tests (`two_nodes_one_at_genesis` and the like) mostly do not exist yet.
- No proof or attack bytes made.
- The FRI soundness and zero-knowledge argument was not re-proved.
- Phone and WASM timing were not measured.
- `bhram-wallet` on branch money is still being written by its worker (a870a1f, 9905578, "not compiled"). I checked how it waits after a restore; the rest of that change I did not review.

## Order I would fix it in

A11 (small, and the fix of A4 depends on it), A4, the restored-wallet mark in A3, then A1 and A2 once decided, then A12, A5, A8, A9, A10, A7.

## What needs the owner (through the coordinator)

- A1: an upgrade or activation rule for module versions, or another meaning for a stop.
- A2: a separate transport for private submissions in the wallet.
- A12: fee steps for private payments.
- A7: whether to change the address format.
- A3 and A5: one expiry and anchor rule in the spec for every wallet.
