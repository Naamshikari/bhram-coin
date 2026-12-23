# Private pool

Money goes into the pool in the open, moves inside it without anyone seeing sender, receiver or amount, and comes out in the open. The code is `crates/bhram-private`.

**This is a test network without value. The circuit, the code around it and the zero-knowledge part of the proof library have had no outside review.** A mistake in a circuit is silent: it would let someone create private money. The turnstile limits that damage to what is in the pool; it does not prevent it.

## What is public and what is not

| | shield (32) | transfer (33) | unshield (34) |
|---|---|---|---|
| amount | public | hidden | public |
| who pays | public | hidden | hidden |
| who receives | hidden | hidden | public |
| fee, time, that a pool transaction happened | public | public | public |

**To a module (36)**: as an unshield, but the money goes to another module of the ledger, with up to 1,024 bytes that say what for and, behind the pool's proof, a proof of that module's own. Amount and purpose are public, the payer is hidden. If the module refuses, nothing has happened. Self-naming notes are armed this way (SELFNAME.md). It costs at least 0.04 BHRAM, the second step, for two proofs.

**From a module**: `receive` makes a private note for a public owner and amount (`state::deposit_public`). No transaction shows it, so the pool keeps a list of those of the current block (`state::public_deposits`), and nodes add them to what they serve to wallets.

Under the emergency lock kinds 33, 34 and 35 go on; 32 and 36 stop.

Still visible: how much is in the pool, which past root a payment used (roughly when the wallet last synced), and the sending computer's network address unless the app routes it (Tor, stem, Nym). Taking out the amount that was just put in links the two for anyone who looks. Few users means a small crowd to hide in; no proof changes that.

## How it works

A note is a commitment `BLAKE3(owner, value, 24 random bytes)`. Commitments are leaves of an append-only tree of depth 28; when 2^28 notes are in, the next tree starts. Spending publishes a nullifier, `BLAKE3 keyed with the owner's nullifier key (commitment, position, tree number)`, which cannot be linked to the note and can appear only once.

Every transaction spends two notes and makes two (missing ones are dummies worth nothing, not distinguishable from outside) and carries one proof that:

1. each spent note's commitment opens to an owner derived from a spend key and nullifier key the prover knows;
2. each spent note is in the tree with the given root, or has value 0;
3. each nullifier is the only possible one for that note, if the note is worth more than 0 (for a note of value 0: PRIVATE-SPEC.md, section 9);
4. every value is below 2^49 (the cap needs 48.4 bits);
5. spent + entering = made + leaving + fee, over the integers.

The proof absorbs the id the transaction would have with an empty proof and no signatures: genesis hash, kind, inputs, outputs, fee, height limit, encrypted notes. Changing any of these, or using it on another chain, invalidates it.

**Turnstile.** The pool's balance is counted twice, by the ledger's bucket and by the pool's own record; both refuse an overdraft before anything changes, and they are compared every epoch.

**Keys.** All from the 24 words. The spending key spends. The viewing key finds incoming notes and sees when they are spent, and cannot spend. Notes are encrypted with ML-KEM-768 and X25519 together. The one-byte view tag comes from the ML-KEM secret only, so it saves time without giving anything to someone who breaks X25519. An address is 1,248 bytes (2,533 characters as text): a post-quantum key does not get smaller, so it is for copy-paste and links, not for reading aloud. It starts with `bhrp2` and a **check number** of 16 bytes, a hash over the owner part and both encryption keys. Someone who carries the address from payee to payer could put their own encryption keys in and make the check number fit again; the payee would then never find the money, and the swapper would read the amount. No format can show that by itself, so both apps show the check number for comparing by another way (`PoolAddress::check_number`). A wallet restored from the words finds its unspent notes by replaying the chain; whom it paid earlier is not recoverable.

**Following the pool.** A wallet needs 2.5 KB of each payment (`Compact`), not the 160 KB with the proof, and keeps about 1 KB per own unspent note, however large the pool grows. The ledger's record holds a running hash over everything served this way; comparing it, proven against a final header, shows whether a node left out, reordered or altered anything, encrypted notes included.

**Into the tree.** Only two things add a note: a transaction whose proof was accepted, or a deposit by another module with a public owner and value, where the pool computes the note itself and adds exactly that value. No interface takes a ready-made commitment (rule and reason: PRIVATE-SPEC.md, section 9).

**Signatures and recovery.** Private notes have no signature: the proof shows knowledge of the spend key, and that rests on BLAKE3 alone. A break of Ed25519 and ML-DSA therefore does not open them, and they need no emergency switch. The recovery of KEYS.md does **not** cover them: a recovered wallet's new owner gets its public notes only. Whoever still has the 24 words still has the private spend key and moves private notes with an ordinary payment; if someone else has the words, only being faster helps. There is no way to change that without publishing which private notes belong to a wallet.

**Restored wallets: link or wait.** A payment sent and not yet in a block is known only to the wallet that sent it. If that wallet is lost and restored from the words, it sees its notes as unspent; paying again with other notes would pay the same debt twice, both payments valid. There are only two ways out (link-or-wait theorem, note 000012, `notes/wallets/paying-once.md`): spend the same notes again, or wait until the lost payment can no longer be taken. So:

1. every shield, payment and unshield must name its end, `valid_until_ms`, at most 24 hours of block time after the block that takes it (`bhram_core::params::MAX_TX_LIFE_MS`, the ledger's rule for every transaction someone signs or pays). Deadlines are set from the time of the newest final block, never from the device's clock;
2. a wallet restored from the words (`PoolWallet::new`) makes no new private payment that a block could take at or before the chain time it was told on finishing its scan plus 24 hours (`restored_at(chain_ms)`, `waits_until`). The same holds after loading a backup that may be older than the last payment: call `restored_at` then. The only way to pay earlier is to send the very bytes of the earlier payment again, if the app kept them (same nullifiers, so it can be taken once);
3. the app's private history finds earlier own payments by their nullifiers, so the user sees what was already paid before approving it again. Whom it paid cannot be read back.

Keys made just now use `PoolWallet::for_new_keys` or `starting_at`, which have nothing to wait for. Finality is by certificates, so a fork that brings back an expired payment needs more than a third of the validators to fail.

## What every wallet does alike

A payment shows its fee, its end and the root it was made from. If wallets chose these themselves, they would tell wallets, programs and moments apart. So (from version 4 on):

1. **Root.** The first block of each minute makes the tree before it the *anchor* (`state::ANCHOR_MS`), and no other root is accepted. All payments made in one minute show the same root. `PoolWallet::settle` compares the wallet with the chain's record and takes its anchor.
2. **End.** `Terms::at` sets the next full hour of block time plus 22 hours; the pool refuses an end that is not on a full hour. A restored wallet uses the same rule.
3. **Fee.** One of four steps. The chain's record names the one to use (`Meta::fee`): a step up after a minute in which three quarters of the places were taken, a step down after one with under a quarter. Whoever wants to keep others out must take all 15 places of every block at the highest step, 9.6 BHRAM a block instead of 0.15. He can still do it, and he makes everybody's fee rise; it costs 64 times as much.

A node keeps one waiting payment per private note. A second one with the same note is refused unless its fee is a higher step; then it takes the first one's place. That is also how a payment is cancelled or hurried.

These rules do not hide the hour, the fee step or the minute, and an unusual wallet can still pick another hour or step.

## What someone else's node can see

With a node of one's own, nobody is asked anything. A wallet that uses a node of someone else asks it about its public address, so that node knows this address belongs to the asker. The app hands in every payment on a connection of its own: over Tor and Nym on its own circuit, through a proxy under its own user name, which Tor also gives its own circuit. The node still sees that a private payment came in, and when; on a plain connection or a plain proxy it also sees the same internet address on both. So only Tor, Nym or an own node separates the two.

## Choice of proof system

Compared in December 2026 from the crates' source on crates.io, their documentation, and measurements here.

| | version, date | zero knowledge | licence | verdict |
|---|---|---|---|---|
| Plonky3 | 0.8.0, Sep 2026 (0.9 in release candidate) | yes: hiding FRI after [ePrint 2024/1037](https://eprint.iacr.org/2024/1037), salted trees, and it refuses parameters without enough masking rows | MIT or Apache-2.0 | **chosen** |
| Stwo | 2.3.0, Jun 2026 | no masking or salted commitment in the source | Apache-2.0 | out |
| Winterfell | 0.13.1, Jul 2025 | [its README](https://github.com/facebook/winterfell): "NOT perfect zero-knowledge", "NOT ready for production use" | MIT | out |
| Triton VM | 9.1.0, Nov 2026 | yes | MIT or Apache-2.0 | out: states only conjectured security, and rests on an arithmetic hash. Not measured |
| Plonky2 | 1.1.0, May 2025 | yes | MIT or Apache-2.0 | superseded by Plonky3 |
| SP1, RISC Zero, OpenVM | active | not evaluated: general machines, far heavier than one fixed circuit on a phone | | out |

Plonky3 was [audited in 2024](https://leastauthority.com/blog/audit-of-plonky3/) as "a non-hiding STARK protocol". Its hiding layer is newer and was not covered. Its README warns that hostile proofs may still make the verifier panic; `verify` catches that and treats it as a refusal.

### Which hash inside the circuit

Poseidon2 makes the smallest circuits. In 2026 new algebraic attacks lowered the estimated cost of attacking some of its parameter sets from 2^164 to 2^126 and from 2^174 to 2^123, and in August the Ethereum Foundation dropped the Poseidon family from its plans in favour of ordinary hashes. No full version is broken ([summary](https://www.zkm.io/blog/why-ethereum-walked-away-from-poseidon), [second source](https://postquantum.com/security-pqc/ethereum-roadmap-drops-poseidon/)). Notes must stay safe for years and cannot be re-hashed later, so the circuit uses **BLAKE3**, an ordinary hash, for everything: notes, tree, nullifiers, the proof's own commitments and its challenges. One hash assumption carries the whole pool. The price was measured:

| Same proof parameters, this machine | hashes | proof | processor time | memory |
|---|---|---|---|---|
| `p3-poseidon2-air`, hashes alone, no pool logic | 128 | 96 KB | 0.2 s | 35 MB |
| `p3-blake3-air`, one row per hash, hashes alone | 128 | 1,267 KB | 2.8 s | 592 MB |
| **our BLAKE3 circuit, whole statement** | 64 | 134 KB | 3.0 s | 559 MB |

So the ordinary hash costs 40% more bytes and a few seconds. (These three rows were measured at the earlier parameters, rate 1/64 and 28 queries; today's figures are under Measured.)

The circuit is our own layout of BLAKE3, half a round per row: 333 columns, 2048 rows, 823 constraints of degree 3.

## Strength

BabyBear field, degree-5 extension (154 bits), rate 1/32, 36 queries, masks as many as trace rows. Proof of work: 20 bits before the queries, 14 before the challenge that batches all openings, 8 before each of the three folding challenges.

| What is assumed | bits |
|---|---|
| nothing unproven, by the bound of 2020 ([BCIKS20](https://eprint.iacr.org/2020/654), Theorem 8.3, m = 3), the longest in review | **101.8** |
| nothing unproven, up to the Johnson bound by Plonky3's calculator | 109 |
| nothing unproven, unique decoding only | 54 |
| an unproven conjecture about random words (not relied on) | 128 |

The test `proves_and_verifies_with_at_least_100_proven_bits` fails if either of the first two is below 100. What to know about them:

- The 2020 figure is the weakest of its three terms put together: batching 106.4, each folding 107.2, the queries 102.0. Plonky3's calculator does not offer that bound, so it is our own arithmetic (`proof::security_2020`); for the earlier parameters it gives 89, the same as the independent design check (DESIGN-CHECK-1, P1), which is the check of the formula. The work before batching and folding costs the prover well under a second.
- The 109 rests on recent papers: the calculator uses [ePrint 2026/2056](https://eprint.iacr.org/2026/2056) (September 2026, partly machine-checked, little time in review). The parameters were raised so that the claim of 100 bits no longer depends on it.
- The stronger conjecture many STARKs used, up to capacity, was refuted in 2025 ([ePrint 2025/2046](https://eprint.iacr.org/2025/2046) and others). We do not use it.
- The number is for each round of the proof, with BLAKE3 treated as a random function, as usual.
- It is a classical number. No quantum attack on this structure is known beyond generic search, which can at best about halve the exponent. Commitments and tree have 256-bit digests.
- Privacy needs, besides the masking, 32 random bytes per transaction. They are hashed together with a secret of the payer (the spending key; for a shield, the depositor's own) and with everything being paid. So if they are weak or repeat, an outsider still cannot test whom a shield paid, and two different payments never share a mask, a blinding or an encryption key. The same payment made twice with the same bytes is the same transaction.

## Two verifiers

Every proof is checked by two programs: Plonky3's verifier behind the rules of `proof.rs`, and `bhram-verify2`, written from PRIVATE-SPEC.md alone by someone who had seen neither. They share the BLAKE3 crate and nothing else. A payment needs both (`second.rs`), in a node and in the wallet before it sends.

If they differ, one of them is wrong, and nobody knows yet which. Then:

1. The payment is refused with `ALARM: the two verifiers of the private pool disagree about this proof`. It could not have done harm: both had to accept.
2. The node reports it and sends a *dispute* (`Dispute::about`, kind 35): the statement and the proof, nothing else, free and unsigned. It is valid only if the verifiers really differ about it, so nobody can stop the pool with a good proof or a bad one.
3. In the block that carries it the pool stops, at every node alike: no shield, payment or unshield, from the next transaction on. The record (`Stop`: version, height, transaction, which verifier accepted) is part of the state. Public payments, epochs, the supply audit and the other modules go on, and the pool's money stays in its bucket.
4. The stop holds for the version of the pool that caused it and all before. A new program alone does not end it: the network's rules name each module's version, and a program with another one does not run on this chain. A corrected version comes in by the repair vote of the validators (LAW-KERNEL.md, branch lawkernel). It reads the same table: every note, nullifier and root stays, and no record may go. The program keeps the old version beside the new one, fault included, because blocks from before the repair, the one with the dispute among them, must be judged as they were then. Until such a repair is voted, private money stands still, and going out is closed as well: a proof that lies is how false money would leave.

A node must not stop by itself: it would then refuse blocks that others accept, and a disputed proof sent to half of the network could split it. The price is stated plainly: whoever finds such a proof can stop private payments until the program is corrected. Private money cannot be moved in that time, and it is not lost.

No proof is known on which the two differ, so the test makes the second one lie (`src/module/tests.rs`).

## Measured

On the shared build machine (2 cores, many other jobs running, so wall time was 3 to 10 times the processor time). Single thread. Rate 1/32, 36 queries, 22 Dec 2026, load average 15 to 19.

| | |
|---|---|
| proof | 157 to 159 KB; at most about 164 KB (test `the_largest_proof_fits`), refused above 170 KB |
| whole transaction | shield with one signer 159 to 161 KB (five measured) |
| make a proof and check it, native, whole shield from the words | 1.5 s of processor time, 288 MB peak |
| the same in WebAssembly (Node 22, no SIMD) | 3.1 s of processor time, 291 MB, 1.1 MB module, no imports |
| check a proof, both verifiers | least of 200: 19 ms (first 9, second 10); median 32 ms at load 10 |
| look at someone else's note while scanning | 76 microseconds under load (earlier measurement; scanning did not change) |

No phone was available. The memory halved with the rate; it is still almost all the extension of the trace.

## Limits

- Per block: the ledger allows 300 units of proof work and a pool transaction asks for 20, so 15 per block.
- Fees: only 0.01, 0.04, 0.16 and 0.64 BHRAM (`body::FEE_STEPS`), see *What every wallet does alike*.
- Nullifiers are never deleted: 32 bytes of key and overhead each, two per transaction, for ever.
- At most two notes pay at once. A balance spread over many small notes must first be merged by paying oneself.
- Roots stay valid for the last 1,536 minutes in which the pool changed, more than the day a payment may wait.
- A note that came in can be spent after about a minute, not at once.
- The prover does not run in constant time and does not wipe its working memory: someone with access to the machine while it runs may learn something.
- A node must be built with `panic = "unwind"`, or a hostile proof could stop it; the `ledger` feature refuses to compile otherwise.
- Not shown: that nobody can turn one valid proof into another for the same payment. It would change the transaction id, not the payment, and the nullifiers stop the second one. Wallets should recognise their payment by nullifier.
- Only `p3-blake3` calls a part of the `blake3` crate that is marked unstable; that is why both versions are pinned exactly.

## Tests

`cargo test --release -p bhram-private --features ledger,bhram-ledger/testnet` (the proof tests need `--release`).

- `circuit.rs`: every one of the 681,984 cells of a trace is changed once; each change breaks a constraint except in a listed set of unused cells, and each of the 823 constraints is broken by some change. Changed as whole runs, exactly three more are free: the kept key before the first use, the position outside the path, the dummy flag of the outputs (`unused_column_runs`; why they are harmless: PRIVATE-SPEC.md, 4.5). Plus: slots borrowed from another valid trace, false membership, dummies with value, wrong keys, second nullifiers, wrapped values, every public value.
- `proof.rs`: the same frauds through the real prover, refused by the real verifier; one proof against 100 altered statements; wrong heights; damaged and hostile bytes; masks.
- `pool.rs`: from words to payment and back, viewing key, tampering, replay, other chain, double spend, weak randomness.
- `src/state/tests.rs`: random sequences with the proof check left out never overdraw; root window; full trees; deposits of other modules.
- `src/module/tests.rs`: a disagreement in real blocks stops the pool and nothing else.
- `ledger.rs`: real blocks with the supply audit after each.
- `vectors.rs`: 67 proofs with the reason each must get, and one whole transaction; 8,099 damaged proofs and 5 double faults made by the author of the second verifier. Both verifiers must give the same reason each time.
- `fuzz/`: coverage-guided fuzzing of all decoders and the verifier; 96,000 runs in 25 minutes found no wrong answer and no panic, not even a caught one.
