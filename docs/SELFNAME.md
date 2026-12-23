# Self-naming bonded note (research invention A)

Crate `crates/bhram-selfname`. Test network, no value, no outside review. Ledger module 6, kinds 72 to 75, in every node's module list. **No device family is switched on, so today nobody can put up a bond**; section 10 says what is missing. Status words as in OFFLINE.md: `Bonded` offline, `Settling`, `Final`.

**Only for devices with a hardware lock that no older disk brings back** (section 5). Everybody else uses the linkable bonded note of bhram-offline.

## 1. Idea in one line
A note is armed online with a zero-knowledge proof. At the tap it is opened for one challenge chosen by the payee. One opening shows nothing about the payer. Two openings for different challenges give the payer's bond secret, which cuts the bond and flags the wallet. It prevents no copy; it makes a copy name its maker.

## 2. Protocol (version 2, after design check 1)

Hash. Every hash inside the proof is one BLAKE3 keyed compression of a 64-byte block, with a fixed key per role (`leaf`, `chain`, `bond`, `node`, `tag`), derived from the network id. Outside the proof, ids use `tagged_hash` (SHA3-256).

Values. `s` and every `x` are 256-bit strings read as 16 limbs of 16 bits. `x + s` is limb-wise addition mod 2^16, range-checked in the proof.

- `s` = bond secret, derived from the 24 words in its own domain. Knowing it spends nothing.
- `B = H_bond(s || 0)` stands publicly on the bond account.

Bond (kind 72, signed by its owner, with the hardware's statement of section 5). One fixed size (1,200 BHRAM: 3 times the most that can be alive, 4 notes of 100). After 7 days the ledger puts `B` into the bond tree (depth 20). A place freed by a leaving bond is used again. Every root stays good until one hour after the next one; a leaving bond stays locked for that hour plus the whole life of a note.

Arming (online, one transaction, kind 36 of the private pool: "to a module"). It spends private notes and carries two proofs, the pool's and the note's. The pool's is made for the whole transaction with the record in it, the note's for the record, so neither can be used with another. `n = 77` pairs.
1. Fresh random `x[i,0]` from the operating system, never from the words. `x[i,1] = x[i,0] + s`.
2. `L[i,b] = H_leaf(x[i,b] || i || b)`, `h_{i+1} = H_{key=h_i}(L[i,0] || L[i,1])`, `R = h_n`.
3. Slot tag `T = H_tag(s || epoch || j)`, `j < 2`, epoch = 6 h.
4. A key pair for this note alone; the record holds its commitment `tap_key`.
5. STARK proof of: 2 and 3 hold for one `s` whose `B` is under the bond root. Public: `R`, root, `T`, epoch, and a digest of the whole record and the chain.
6. The record also names `refund_owner`, a pool address used once. If nobody claims, the pool itself makes the refund with `deposit_public(owner, value, blinding)` from the note's **public** value; the blinding follows from the note's id.

Tap (offline).
1. Payee sends `req = (its key, the pool address to be paid, 32 random bytes, time)`.
2. `c` = 77 bits of `H(note id, req)`. The payer fixes `req` in its journal and its hardware lock (section 5), and only then sends the opening `(x[i, c_i], L[i, 1-c_i])` and the tap key's signature on `(note id, req)`.
3. The payee checks: the note is final on chain, its own sync is under 24 h old, age limit, `c` computed by itself, opening gives `R`, signature, no known flag fits, not accepted here before.
4. One hop. The payee cannot open the note again.

Claim (online). Kind 75. **Signed by the payee named in `req`, and paid to the pool address named there.** The payee needs no other money: the fee, at most 0.1 BHRAM, comes out of the note. The first is paid after 6 h, by the ledger itself, straight into the pool; no second transaction. The payee's key is public with the claim, so a wallet makes a new key and a new pool address for every note. A second valid one with another `c` gives `s`.

Payout after a copy. The penalty (one largest note) goes to insurance and burn at once. The rest waits until no more claims can come. The claim that proved the copy is paid first and in full; later ones are paid in full too while the bond stands for them, and in equal parts beyond that (`rules::later_share`), so that claims of the thief's own never turn his loss into a gain. Nobody without the tap key can make a claim, also when `s` is public.

Money. The module holds bonds and values in its own bucket and counts them again from its records at every epoch. It has no other way in than a bond's inputs and the pool, and no other way out than the pool, insurance, burn, the owner of a bond, and a claim's fee.

Under the emergency lock (KEYS.md) nothing is armed. A tapped note can still be claimed in its normal time, by anybody who has the claim, unsigned and free. The right to be paid rests on hashes: only the payer could give the opening, and payee and pool address are in the request, whose hash is the challenge, so nobody can turn the money to himself. The receiver is paid when the claim time is over. A second one shown for the same note names the payer and his bond is cut, because that proof needs no signature either. But once `s` is public, whoever can forge the note's signature can open it for himself. So nobody who is in doubt is paid: the value and the rest of the bond stay for the release that ends the lock (`Open::doubt`, `Flag::doubt`), and a forger wins nothing. Claims from before the lock are paid as usual. **Nothing goes back to the payer except a note that nobody showed.** Once the last can no longer be claimed, anybody may send a bond that was not cut home, unsigned, to its owner's address, where the backup key spends it.

## 3. The four games
1. **Double spend without naming.** Two payees each hold a payment of one note that checks, and no bond on record follows from their claims.
2. **Framing.** All payees, the network and the timing are hostile; the honest payer crashes anywhere. Its bond is cut.
3. **Linking.** From everything public, guess which of two bonds made a note.
4. **Claiming for somebody else** ("clearability" in DECaMeL, ePrint 2026/3329). Take, or cause to be recorded, a claim in an honest payee's name. This is S1; the payee's own signature answers it.

## 4. Why each should hold, and what it rests on
Assumptions: BLAKE3 compression is collision resistant and random-looking on unknown input; the STARK is sound (section 8) and hides its witness (Plonky3's hiding FRI, not audited); the system's random generator is good.

- **Game 1.** The proof forces one `s` with a bond on record into all 77 pairs. Different challenges differ in a bit, and that pair gives `s`. **Equal challenges name nobody**, so the search for a second request with the same `c` must be hopeless: see S8.
- **Game 2.** Another opening needs an `x` nobody has seen. An honest payer never opens twice: journal and hardware lock (section 5).
- **Game 3.** Each revealed `x` is uniform, `T` is a random-looking function of `s`, `R` a hash of fresh values, the tap key is fresh. What is left is metadata (section 6).

## 5. Storage rules that make game 2 hold
- A note is opened only for the journalled request, any number of times. The request is on file, and fixed in the hardware, before any byte of an opening exists.
- `x` and the tap key never enter a backup and do not follow from the words.
- Two devices of one owner share `s`, never a note.
- A journal that starts again answers only for notes made after that.

Three locks (`wallet.rs`), each with the reason why it holds written beside it:

| Lock | Hardware | An older copy of the disk | A crash in between |
|---|---|---|---|
| `Guard` | TPM 2.0 NV index holding the journal's running hash | all armed notes given up | goes on where it stopped |
| `OneUse` | Android: a key per note with `setMaxUsageCount(1)`, only where hardware enforces it (attestation tag 405) | opens nothing for a second request | that note given up |
| `Counted` | iPhone: the counter of an App Attest key | all armed notes given up | all armed notes given up |

"Given up" costs nothing but time: the value returns after the claim deadline.

- `s6_no_lock_opens_twice_on_random_histories` runs all three through copies, rollbacks, crashes between any two writes, parallel apps and fresh starts. It found two faults on 22 Dec, both repaired: a journal started anew answered for older notes, and a disk copied between two writes could open a note again.
- **Not tested: real hardware.** The chips are models of what the makers' documents say. The code of the apps that calls TPM, Keystore and App Attest is not written (section 10).
- **Not covered:** hardware that can itself be rolled back (a virtual machine's snapshot with an emulated TPM). Such a device must not get a bond, and only the statement below can tell.

The ledger takes a bond only with a statement of the device's own hardware about this chain, this owner, this bond and this epoch or the last (`hardware.rs`; parsers in `bhram-offline/src/attest`). It is about that moment. An owner who wants to cheat can still copy his notes: then the copy names him. The statement protects honest owners from their own old disks.

| Lock | What must be shown | Checked against |
|---|---|---|
| `Guard` | `TPM2_NV_Certify` over a plain, lasting NV index of 32 bytes, signed by an attestation key whose certificate names an accepted maker. Virtual TPMs (`MSFT`, emulators) are not on the list | certificates of three real Windows computers; the WebAuthn standard's vector for the envelope; whole statements of swtpm under a root made for the test |
| `OneUse` | key attestation with use limit 1 (tag 405) in the hardware's list, and all rules of the chip tier | the standard's vector and one published chain for the parser; made-up chains for the rules |
| `Counted` | App Attest object of a new key | a real production object of another app |

No public example of an NV statement from a real chip, or of a real Android key with tag 405, was found.

## 6. Metadata
Expiry follows the time of arming, which is public. Fixed values and one bond size. The set a note hides in: bonds under the root it used. The first notes after a bond joins give it away, so a wallet waits a random time of up to a day. With few users the set is small and **the app must show its size.** Arming needs Tor or stem routing, and money from the pool in the same transaction, or its fee names the payer.

## 7. Findings and their permanent tests (`tests/findings.rs`)
| | Finding | Repair | Test |
|---|---|---|---|
| S1 | a claim could be copied and redirected | signed by the payee, paid to `req.payee` | `s1_*` |
| S2 | refund commitment of unknown worth could empty the pool | the pool builds it from the public value | `s2_*` |
| S3 | after a copy anybody could forge claims | per-note tap key; proving claim paid first | `s3_*` |
| S4 | arming proof of about 2.5 GB | rate 1/16 | `s4_*`, `arm_probe` |
| S5 | every unbond spoiled proofs being made | roots expire by time, at most one a block, none pushed out; bond waits | `s5_*`, `a_root_survives_*` |
| S6 | restored storage framed an honest payer | three hardware locks (section 5); no bond without hardware | `s6_*`, `sim.rs` |
| S7 | unbounded work per block, tree filled for good | one queue, reused places, also those of cut bonds | `s7_*` |
| **S8** | **found here, critical:** S4 was first repaired with 35 pairs. A cheat who paid a shop then needs 2^35 hashes, seconds on a graphics card, to find a friend's request with the same `c`. One opening serves both, the friend claims first, the shop is refused and nobody is named | 77 pairs; fits the same memory at rate 1/16 | `s8_*` |
| **S9** | **found while connecting:** a bond id and a claimant's address are any 32 bytes their maker likes. Stored as they are, one could pass for a record that holds money; the recount at the next epoch fails and no block is made after it. bhram-offline had this fault, with a receiver's address, and it stopped a test chain | every record starts with a byte that says whether it holds money | `no_id_looks_like_money`, `a_receiver_named_like_a_record_...` in bhram-offline |

S1 to S7: each repair was taken out again, one at a time (25 changes to the code on 22 Dec, before the rules moved to ledger records); every time at least one of these tests failed.

S8 leaves a chance of under 1 in 1,000 for a hundred cards of 10^10 hashes a second working for the whole claim time, for one note of at most 100. A quantum search would need about 2^38 steps one after another in 78 hours. (The claim time grew from 30 to 78 hours on 23 Dec 2026; the test `s8_*` counts with the new one.)

## 8. Measured
On the shared build server (2 processors, busy), release build. **No phone was measured.**

| | |
|---|---|
| Arming: memory | 602 MB, the private pool's size (559 MB) |
| Arming: work | 6.3 to 8.0 s of processor time with both checks (23 Dec, three runs; 6.7 to 7.2 s before the parameters of that day, so no difference that can be seen), 8,192 rows, 253 of 256 compressions used |
| Proof | 210,235 bytes, 44 queries, rate 1/16, work of 20, 16 and 12 bits (197,022 bytes before, with 41 queries and 20, 12, 4); at most 217,876. Checking 9 to 13 ms by the first verifier |
| Proven soundness | **101.2 bits by the bound of 2020** (BCIKS20, Theorem 8.3, best slack m = 5), the measure the private pool uses: batching 103.2, each folding 106.1, queries 101.9. By unique decoding alone 60. The parameters before had 95.1 by the bound of 2020, found by the author of the second verifier; the 101 claimed then rested on papers of 2025-2026 only |
| Tap | 12,277 bytes; 5.9 ms to pay, 1.7 ms to check |
| Linking, 1,000 pairs of notes | five simple distinguishers, best advantage 2.6% (noise 3.1%) |
| Timing | the last bond to join made the note: 88% if armed at once, 12% after a random wait of up to a day |
| Honest payers through crashes, restores, rolled-back disks | 20,000 taps, 16,277 crashes, 105 restores, 21 rolled-back disks: no honest bond cut. The research note asks for 1,000,000; run it with `TAPS=1000000` on the heavy runners |

Rejected shapes (measured): 64 pairs at rate 1/32: 1,200 MB; at rate 1/8: 303 MB but 247 KB. Linking against a real attacker is not measured, only these distinguishers.

**Does it fit a phone?** By memory it asks no more than a private payment, so where that works this works, once per note, before leaving the internet. That is an expectation. The arming transaction is about 375 KB; for it the core's limits went up to 392 KiB for a module's proof and 416 KiB for a transaction.

## 9. Compared
See docs/OFFLINE-COMPARED.md. The principle (a second spend reveals the spender) is Chaum, Fiat and Naor, 1988. The alternative that proves at the tap instead of before it (section 9 of version 1, "split") was not built or measured here.

## 10. For the engineers of the apps
Nothing below exists yet. Each needs a review and a run on real devices before its family goes into a genesis file.

**The device.** Implement one of three traits of `wallet.rs`; each says in its comment what the hardware must promise.

| System | Trait | Calls | Evidence for the bond |
|---|---|---|---|
| Windows, Linux with a TPM | `Guard { head, advance }` | NV index of 32 bytes, name algorithm SHA-256, plain type, not ORDERLY, not CLEAR_STCLEAR; `NV_Read`, `NV_Write`. A plain index has no compare-and-write, so `advance` reads, compares and writes under a lock that all copies of the app on the machine share | `Evidence::Tpm`: AK certificate chain with its root, `TPMS_NV_PUBLIC`, `TPMS_ATTEST` and `TPMT_SIGNATURE` of `NV_Certify` (SHA-256) |
| Android | `OneUseKeys { make, use_up }` | `setMaxUsageCount(1)`, only with `FEATURE_KEYSTORE_SINGLE_USE_KEY` | `Evidence::Android`: chain of one such key made for this |
| iPhone | `CountingKey { count }` | App Attest assertion; the counter from its authenticator data | `Evidence::Apple`: the attestation object |

The 32 bytes to be signed are `hardware::Subject::challenge()`. `Durable` is the app's file or database; a successful `put` must survive a power cut.

**The wallet.**
1. Bond: `Call::Bond`, amount `rules::bond_amount`. Wait 7 days, then a random time of up to a day.
2. Arm: read the bond's place and path (`Rules::place`, or the records under `tree::node_key`), `Payer::arm`, then `Arming::from_pool` and `PoolWallet::forward`. The two proofs are made one after the other, so memory stays at that of one. `Fresh` holds what must be new each time; for `refund_owner` take `address().owner()` of the next account of `SpendingKey::from_mnemonic`.
3. Tap: the payer sends the record and a `bhram_offline::ledger::Certificate` about `records::note_key`. The payee checks with `Payee`, and `KnownValidators` as its `Anchor`.
4. Claim: `Call::Claim` without inputs, signed by the payee's one-time key. The money appears in the pool's list of payments as a public deposit; every pool wallet of that address finds it.
5. Flags: `state::cuts_from`, or the records under `records::cut_key`. The secrets go into `Payee::flags`.

**Where a node learns too much.** Asking a stranger's node for one bond's path just before arming tells it who arms. Use an own node, or load the whole tree. The path is not served by an API call of its own yet.

## 11. Two verifiers
Every arming proof is checked by two programs, in the ledger and in the wallet that makes it (`second.rs`): Plonky3's verifier behind `proof.rs`, and `bhram_verify2::selfname`, written from [SELFNAME-SPEC.md](SELFNAME-SPEC.md) alone by someone who had seen neither the circuit nor this crate. They give the same answer, reason included, on all vectors and on 1,922 proofs with one changed byte (1,834 with the parameters before).

If they ever differ, one is wrong. The arming is refused, and the node puts the proof on the chain by itself (kind 76, free, unsigned, valid only if they really differ). From that block on no note is armed, at every node alike, until a corrected version comes. Notes that are armed are claimed, paid and refunded as before, bonds leave as before, and the pool goes on. No coin could have been made in either case: the value of every note comes from the pool's bucket.
