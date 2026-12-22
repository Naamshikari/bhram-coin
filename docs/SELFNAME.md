# Self-naming bonded note (research invention A)

Crate `crates/bhram-selfname`. Test network, no value, no outside review. Status words as in OFFLINE.md: `Bonded` offline, `Settling`, `Final`. This file was written before the code; section 8 records what the paper attack changed.

## 1. Idea in one line
A note is armed online with a zero-knowledge proof. At the tap it is opened for one challenge chosen by the payee. One opening shows nothing about the payer. Two openings for different challenges give the payer's bond secret, which cuts the bond and flags the wallet.

## 2. Exact protocol (version 1)

Hash. Every hash inside the proof is one BLAKE3 keyed compression of a 64-byte block, with a fixed key per role (`leaf`, `chain`, `bond`, `node`, `tag`), derived from the network id. Outside the proof, ids use `tagged_hash` (SHA3-256) from bhram-core.

Values. `s` and every `x` are 256-bit strings read as 16 limbs of 16 bits. `x + s` is limb-wise addition mod 2^16. Limbs are range-checked in the proof, so the BabyBear field (31 bits) never wraps.

Keys.
- `s` = bond secret, derived from the 24 words with its own domain (`bhram2 selfname bond v1`). It is not a spending key: knowing `s` spends nothing.
- `B = H_bond(s || 0^32)`. The bond account stores `B` publicly.

Bond. A wallet deposits a fixed bond for its tier (section 5) and publishes `B`. After 7 days (`wallet_age_ms` of bhram-offline) the ledger appends `B` to the tier's bond tree (depth 20, BLAKE3 nodes). Fixed sizes keep every bond of a tier alike.

Arming (online, one transaction).
1. Pick 64 fresh random `x[i,0]` from the operating system (never from the words). `x[i,1] = x[i,0] + s`.
2. Leaves `L[i,b] = H_leaf(x[i,b] || i || b || 0)`.
3. `h_0 = chain start key`, `h_{i+1} = H_{key=h_i}(L[i,0] || L[i,1])`, `R = h_64`.
4. Slot tag `T = H_tag(s || w || j || 0)` for the tier's window number `w` and slot `j < J` (J = 2).
5. Proof `P` (STARK, Plonky3 hiding FRI, same parameters as the private pool) of: there are `s`, `x[0..64,0]`, `j`, a path, such that steps 2 to 4 hold, `H_bond(s)` is a leaf under the public bond root, and `j < J`. Public: `R`, bond root, `T`, `w`, and a context digest (genesis, tier, value, expiry) absorbed into the challenges.
6. Value `v` is funded from the private pool (an unshield whose receiver is this module). Version 1 of the crate takes the funding through the host; wiring to bhram-private is not done.
7. Ledger checks: proof, root is the current or a recent root of that tier, `T` and `R` never seen, `v` is an allowed denomination of the tier, `w` is the current window, bond not flagged. It stores the note record `N = tagged_hash(R, v, tier, w, expiry, T)` with `expiry = end of window w + life of tier`.

Tap (offline).
1. Payee sends `(payee key k_p, nonce n (32 random bytes), time t, last sync)`.
2. Payer checks age limits, computes `c = first 64 bits of tagged_hash("selfname challenge", N, R, v, k_p, n, t)`, and writes `(N, c, k_p, n, t)` to its journal durably. Only then does it send the opening `O = (x[i, c_i], L[i, 1-c_i]) for i < 64` with the note record and its finality certificate.
3. Payee checks: certificate (note is final on chain), its own freshness (synced within 24 h), age limit and expiry, note not seen before, recomputes `c`, every revealed `x` gives the leaf, the chain gives `R`, and the note is not from a flagged `s` (for every flagged `s`: `H_leaf(x[0,c_0] ± s ...) != L[0,1-c_0]`). The payee may verify `P` too; the ledger already did.
4. One hop: the payee cannot pass the note on, because it cannot open for another challenge. It redeems online.

Claim (online). The payee sends `(N, k_p, n, t, O, payout)`. The first valid claim on `N` is paid `v` after `settle_ms` (6 h). A later claim with the same `c` is a duplicate and is refused. A claim with a different `c` triggers extraction.

Extraction. Two valid openings with `c ≠ c'` differ at some bit `i`. Then `s = x[i,1] - x[i,0]` limb-wise, checked by `H_bond(s) = B` for some bond on record. The bond is cut, `s` and `B` are published as a flag, and the wallet is flagged for good.

Refund. If no claim arrived by `deadline = expiry + claim_grace` (bhram-offline's `deadline`), the payer gets `v` back to an address given at arming.

Payout after a proven copy (bhram-offline rule). Of the bond, `penalty_ratio / bond_ratio` goes at once to insurance (within its cap) and burn. The rest waits `settle_ms` and is split equally among harmed claimants of that wallet's notes, at most one note value each. Claims after the deadline are refused. Total paid never exceeds note + bond − penalty.

## 3. The three games
1. **Double spend without naming.** The adversary arms notes, then outputs two openings of one `N` that both verify with challenges `c ≠ c'` from honest payees, and no `s` with `H_bond(s) = B` for a bond on record follows. Wins if that happens.
2. **Framing.** The adversary controls every payee, the network and the timing, may crash the honest payer at any step and restore its storage per the rules in section 6. Wins if the ledger extracts the honest payer's `s`.
3. **Linking.** The adversary sees the whole chain (bond deposits with their depositors, arming records, all claims with openings) and controls payees. Given one opening, it guesses which of two bonds (same tier, both mature, both arming in that window) is behind it. Advantage = `|Pr[right] − 1/2|`.

## 4. Proof sketches and assumptions
Assumptions: (A1) BLAKE3 compression is collision resistant and behaves as a random function on unknown inputs; (A2) the STARK is sound to about 100 bits (to be computed for this circuit by Plonky3's calculator, Johnson bound, no conjecture), and is zero-knowledge (Plonky3's hiding FRI, ePrint 2024/1037; this layer is not audited); (A3) the operating system's random generator is good; (A4) payees choose a fresh nonce.

Game 1. By (A2) the armed `R` was built from pairs with `x[i,1] − x[i,0] = s` for every `i`, and `H_bond(s)` is in the bond tree, except with probability about 2^-100. By (A1) an opening that hashes to `R` reveals the committed `x[i,c_i]` (a second preimage of a leaf or chain step would be a collision). Two challenges `c ≠ c'` differ at some bit `i`, so both `x[i,0]` and `x[i,1]` are revealed and `s` follows exactly (limbs never wrap in the field). The adversary does not choose `c`: it comes from the payee's nonce through SHA3. Two honest challenges collide with probability 2^-64 per pair of payees, which is the escape chance. **Not covered:** a payee who accepts the payer's challenge instead of computing it, or reuses nonces, can be cheated without the cheat being named; the payee app must compute `c` itself.

Game 2. The ledger extracts only from two verifying openings with different `c`. An opening for `c'` needs `x[i,c'_i]` for every `i`; for a bit where `c'` differs from the one opened, that value is `x[i,c_i] ± s`, which the payee does not know: finding it means inverting a leaf with 256 unknown bits (A1). So the honest payer is safe if and only if it never sends two openings for different `c` of one note. Section 6 makes that a storage rule. **Not covered:** rolling back the device's own storage (section 6).

Game 3. The opening has only uniform values: `x[i,c_i]` is uniform whichever bit was chosen (one-time pad by uniform `x[i,0]`), and the hidden leaf hashes are outputs of (A1) on inputs with 256 unknown bits. `T` is a PRF of `s` (A1). `R` is a hash of fresh random leaves. The proof is zero-knowledge (A2). So the cryptographic advantage is negligible. What remains is metadata: tier, value, window, the time of the arming transaction and its network address, and how many notes a bond arms per window. Section 7 limits them.

## 5. Parameters
| | plain (no chip) | chip |
|---|---|---|
| denominations (BHRAM) | 1, 5, 25 | 1, 5, 25, 100 |
| life | 30 min, full value | bhram-offline half-life, zero at 6 h |
| window `w` | 30 min | 6 h |
| slots per window `J` | 2 | 2 |
| bond | 5 × 2J × 25 = 500 | 3 × 2J × 100 = 1,200 |
| penalty (never paid out) | 4/5 of bond | 2/3 of bond |

At most `2J` notes of one bond are alive at a time (this window and the last), so the bond is the owner's multiple of the largest value at risk. Large bonds are the price of fixed sizes.

## 6. Storage rules that make game 2 hold
- **Journal before opening.** `c` and the payee data are written and synced before any byte of an opening leaves. A note in the journal is opened only for that `c`, any number of times (resending is safe). A different payee or nonce is refused with "reserved for another payee; finish there or wait for refund".
- **Partial openings** are therefore harmless: what was sent belongs to the one `c`.
- **x never in a backup.** The `x` values are random, not derived from the words, and are stored encrypted under a key that cannot leave the device (Android Keystore, iOS Keychain "this device only"). Restore from the words gives `s` but no `x`: armed notes on a lost phone are refunded after the deadline, never opened.
- **Two devices of one owner** share `s` but never share an armed note: arming happens on the device that will pay and the note never moves. Both devices may pick the same slot `j`; the ledger refuses the second tag, nothing is opened.
- **Payee side:** the payee journals its nonce for `N` before sending it, and after a crash reuses it, so a retry asks for the same `c`.
- **Not fixable in software:** restoring an older copy of the *same* phone's storage (a snapshot rollback) brings back `x` with an old journal. That can frame an honest payer. Only a chip with a monotonic counter stops it. The app must say so; plain-tier phones carry this risk.

## 7. Metadata limits for game 3
- Expiry is the end of the window plus the tier's life, not the arming time, so notes of one window look alike.
- Fixed denominations, fixed bond sizes per tier.
- Arming goes through Tor or stem routing; arming at a random moment of the window.
- The anonymity set is: unspent notes of that tier, value and window, from mature bonds of that tier. With few users it is small. **The app must show the size of the set.**
- The value comes from the private pool; funding from a public address would link the payer at once.
- Tags do not link: each window and slot gives a fresh PRF output.

## 8. Paper attack: what broke and what changed
| Attack | Result on the research note's version | Change |
|---|---|---|
| Interrupted tap, payee retries with a new nonce | honest payer named | journal rule, one `c` per note for ever; refund path |
| Restored backup from words | if `x` came from the words: named | `x` from the OS, device-bound, never backed up |
| Snapshot rollback of the same phone | named | **not fixed**; stated |
| Two devices of one owner | safe if notes never move | rule |
| Payee picks `c`, replays, biases | cannot frame (needs an unknown preimage); a biased or repeated `c` only hurts that payee | payee computes `c` itself; claims with equal `c` are duplicates |
| Partial openings | safe under the journal rule | — |
| Field size | `x[i,1] = x[i,0] + s` in BabyBear would leave 31 bits of `s`: brute force | 16 limbs of 16 bits, 256 bits |
| Cut-and-choose soundness | true only because the STARK covers every pair; no sampling, so 64 pairs suffice (not 256): pairs give only challenge distinctness, 2^-64 | 64 pairs, 4 KB opening |
| `s` = wallet secret | publishing it would hand over the wallet | `s` is a bond-only secret |
| What a public `s` allows | anyone holding one opening of a flagged note can open it for any challenge; anyone can arm against the bond | bond leaves the tree, ledger refuses tags of flagged `s` for later windows, flagged notes are recognised offline by the `±s` test |
| Note never armed (proof shown, no transaction) | payee paid by nobody; repeatable without any double spend | payee checks a finality certificate of `N` (as bhram-offline does for lots) |
| Unlimited notes per bond | tags only checked online | tags at arming, `J` per window, live notes ≤ 2J |
| Linking by expiry | expiry = arming time + life names the moment | expiry by window |
| Payout abuse after exposure: fabricated claims, the cheat claiming his own bond back | possible: claims cannot be told from real ones | payouts only from the non-penalty part, equal shares, one note each, deadline; the cheat recovers at most `1/ratio` of the bond. **Real victims are diluted; stated.** |
| One hop | automatic: the payee cannot reopen | — |

## 9. Compared with the simpler proof-after-challenge method
The 2026 demo (github.com/atoranzo/euro-digital-zk, read through a summarising fetcher) proves at the tap: the payer reveals `y = u + r·c` for the merchant's `c` and proves it in a STARK. Two points give `u`. 52 KB, 32 ms to prove, 1.2 ms to check (Winterfell, Goldilocks; issuing bank can link). CFN88 (Chaum, Fiat, Naor) does the same with RSA blind signatures and cut-and-choose over many pairs; not quantum-safe and needs an issuing bank.

The fair alternative here, "split": the heavy proof at arming commits to `(s, r)`, and a small proof at the tap shows `y = r + c·s` for that commitment (about two compressions). Same journal rule, same games.

| | self-naming | split (proof after challenge) |
|---|---|---|
| arming circuit | 3·64 + 22 compressions | about 24 |
| work at the tap | none (look-up) | a small proof |
| opening | 4 KB | a small proof (tens of KB) |
| extraction | one differing bit | one field equation |

Which is better is decided by measurement (section 10). The rule from the research note stands: if the split method meets the tap limit, it is used.

## 10. Measured
Filled in from `cargo run --release -p bhram-selfname --bin selfname-bench` and the kill tests. See the report below.

@@MEASURED@@
