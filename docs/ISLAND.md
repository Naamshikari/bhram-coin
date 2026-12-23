# Island notes (invention B): protocol, limits, model check

Status: test network, no value, no outside review. Crate `bhram-island`; ledger module 5, transaction kinds 64 to 71. Basis: docs/research/nature.md, invention B.

**Idea.** Seven bonded neighbours (keepers) replace the internet for one question: was this note already paid? Five signatures stop a copy. Without five, the note falls back, for a short time, to a bond that makes a copy costly.

Parts are separate so that one can change without the other: `keeper` and `Certificate` (quorum), `Till::accept_bonded` and the bond in `module` (fallback), `journal` (sign once). The radio of the kill tests is in `tests/common/radio.rs`.

## Protocol

| Step | Where | What |
|---|---|---|
| Open | online | Anyone names seven keeper keys, the bond `B` each puts up, the cap `E` on locked value, the fee. No admin afterwards. |
| Join | online | Each named keeper signs and pays `B`. With seven in office, roster 1 exists. A key sits once in its life. |
| Lock | online | The owner locks note `N` (value `v`) to one island **and one roster**, with t1 (pay until) and t2 (claim until). Bond `5v` if it shall have a fallback. |
| Meet | island | Optional: a payer shows lock, keepers and his keys to the keepers beforehand. Later payments then need not carry the 33 KB proof. |
| Request | island | The till makes `c = H(payee key, fresh random number)` for this one sale. |
| Pay | island | The payer writes `N -> c` to its journal, then signs `(N, c)`. Once per note, ever. **Signing is paying.** |
| Vote | island | A keeper checks lock and signature. First `c` for `N`: write to disk, raise the mark, then sign `(N, c, time)`. Same `c` again: same bytes. Another `c`: it returns the first payment, which together with the second is proof of a copy. |
| Final | island | Five votes of different seats = certificate = `Island-final`. |
| Fallback | island | Fewer than five, no conflict seen, bond present, under 30 minutes since the lock, payee synced within 24 h: the shop may accept `Bonded`. |
| Claim | online | Anybody may send `(payment, request, certificate or not)`; money goes only to the payee bound in `c`. |
| Close | ledger | At t2, see below. |

**Ledger rules**
1. A valid certificate on an open note is paid at once, whatever other claims exist.
2. Claims without a certificate wait for t2. One claim gets the note. Of several, up to five are paid in full, the one with the certificate counted; beyond that each gets one part of `n - 4` (`Params::share`), within value + bond - penalty.
3. No claim: value, bond and fee go back to the lock's owner, an address fixed at locking, in exactly the amounts recorded.
4. Two payments of one note, shown by anybody: penalty `v` cut at once (insurance, then fire), wallet flagged for good.
5. Two votes of one keeper for different `c`: bond gone, seat empty. A third is lost, two thirds wait for people his signature harmed. Evidence counts for 17 days after a keeper leaves (longest note life 10 + 7 days), in time, not epochs.
6. A certificate is checked against the roster in the lock, never today's.
7. The deadline clock stands still when the chain does (a gap over 10 minutes between blocks does not count).
8. A new keeper for an empty seat needs five approvals from the last full roster. Each counts for at most seven days (`APPROVAL_MS`). While a seat is empty no new note can be locked; old notes keep their seven.

**Lost or restored devices never sign twice.** A keeper's key is random, lives only inside its journal and is never backed up: no journal, no key. An older copy of the journal is refused because the number of records is also kept where backups do not reach: on computers in the memory of the security chip (TPM 2.0, `crates/bhram-counter`), on phones in the secure element. A computer without such a chip, a Mac and a virtual machine cannot be keepers: their key stores are files that a backup brings back. The same holds for the payer's journal. Rolling back both together (snapshot of a whole virtual machine) is not detected: such machines must not be keepers.

## A stuck note and its way out
A cheating payer can split the votes 4 to 3; then nobody gets five. An honest payer can be cut off after three votes. Keepers must not change their vote, so the island cannot repair it. Ways out: (a) the same payment again, any time before t1; keepers repeat their votes; (b) online, the payee claims without a certificate and is paid at t2; (c) nobody claims, everything returns at t2. To take a note home early, the payer pays it to himself and collects five votes. There is no other early return, because someone may hold a hidden certificate.

## Under the emergency lock (docs/KEYS.md)
Payments and votes are normal signatures, which may be forged by then. So every lock carries a `seal`, the hash of a secret of the payer's device, and every payment shows the secret. Under the lock a payee claims with it until t2, without a certificate and without a fee, and is paid at t2. Two payments of one note are no proof then, but nothing goes back to the payer: what was claimed before the lock is paid, the rest stays in the note (`doubt`) for the release that ends the lock. A note nobody claims goes back as always. The payer, the payee and the keepers they asked know the secret; one of them who also breaks both signature schemes can bring a note into doubt, not take it. Until 22 Dec 2026 every unclaimed note went back to the payer. The wallet has no way to send anything under the lock yet.

## Interface for the wallet
All in `bhram_island`; times in milliseconds, `check` is always `&Real`. The crate has no clock, disk, network or randomness: the caller brings them.

| Who | Type | Use |
|---|---|---|
| Everybody, online | `module::Call` | `kind()` and `body()` make the transaction. Records to read with a state proof: `island_key`, `roster_key`, `lock_key`, `note_key`, `keeper_key`, `payer_key`; ids from `island_id`, `lock_id(genesis, owner, n)`, n = `PayerRec::locks` after the lock. `Islands::bond_for` and `keeper_fee` give what a `Lock` must bring besides the value. |
| Everybody, offline | `ledger::LockProof` | Header, commit and two state proofs. `check(genesis, known validator sets)` gives `(Lock, Roster)`; use no other source for these two. |
| Payer | `payer::Purse` | `create` once, `open(log, mark)` after a restart, `pay(key, lock, challenge, log)`. A purse that does not open: treat all locked notes as spent, wait for t2. |
| Till | `payee::Till` | `new` with 32 fresh random bytes per sale; `request()`, `receive(lock, roster, spend)`, `hear(message)` for each answer, `missing()` for the seats still to ask (`Rank` orders them), `accept_bonded`, `status()`. Then `Call::Claim` with `payment()`, `request()`, `certificate()`, or `Call::CopyProof` with `copy_proof()`. |
| Keeper | `keeper::Keeper` | `create` with a fresh secret and an empty log, `open`, `answer(lock, roster, spend)`, `approve` for a new neighbour. |
| Storage | `journal::Persist` | `append` returns after `fsync`; `mark` keeps the count where backups do not reach. `open` returns the good length: cut the file to it. |
| Wire | `Message` | `Meet`, `Ask`, `Short` in; `Vote`, `Conflict`, `Unknown` out. For sending: `bhram_offline::frames` cuts any bytes into packets that survive loss. |

A payee without any coin claims with no input and no output; fee at most 0.1 BHRAM from the note, `Claim` signed by the payee.

## Model check
`crates/bhram-island/tests/model.rs`, stateright 0.31, breadth first, **whole space**: one note, 7 seats, 2 bad keepers who sign anything, payments to two shops and to the payer himself or a friend, any order and delay of messages, crashes, any number of lost or replaced keepers, a halt of the chain, claims, certificates and refund in any order. Keepers use no clock in the model at all, which covers every clock error.

The model checks the rules, not the program; the program is checked by the kill tests below, by `ledger.rs` and by `real.rs`. Run again on 22 Dec after the change of keys, same counts.

Result with all rules: 170,940 states (cheating payer), 2,340 (honest payer), no failure of: at most one `Island-final`; a certificate in time is paid; money conserved; honest payer never fined; with two payments both payees whole; no note stuck.

Counterexamples came first. Each rule switched off alone breaks it; the shortest runs:

| Without the rule | What the checker found |
|---|---|
| five signatures (four) | 2 honest + 2 bad sign for each shop: two finals |
| write before sign | keeper signs for shop 1, crashes, forgets, signs for shop 2 |
| lost or old disk retires the key | same, after a restore |
| claims wait for t2 | a friend's bonded claim is paid, then the shop's certificate finds nothing |
| refund waits for t2 | payer takes the note back while a certificate is on its way |
| lock on chain, one island | 5 keepers here and 5 there: two finals |
| fresh number per sale | two tills of one shop ask for the same `c`; one certificate satisfies both |
| clock stops with the chain | halt across t2; the first block refunds before the waiting certificate |
| roster of the lock | one of the signers is replaced, the newcomer signs for shop 2 |

**Found by the checker, removed on 22 Dec 2026:** a cheat takes the note home with a certificate and leaves two shops with bonded copies. With a penalty of `4v` they had to share one `v`. With a penalty of `v` up to four such shops are whole, and the cheat still loses.

## With more bad keepers than two
| Bad | Finals possible for one note | Ledger loses | Shops |
|---|---|---|---|
| 0-2 | 1 | 0 | 0 on `Island-final` |
| 3 | 2 | 0 | nothing: the second certificates are worth at most the cap, two bonds, and two thirds of three slashed bonds pay them |
| 4 | 3 | 0 | up to twice the cap, less two thirds of four bonds |
| 5+ | no limit | 0 | no limit |

A certificate for payment 1 and one for payment 2 share at least three keepers, all of them then proven cheats. The ledger pays each note once out of its own lock, so it never loses anything, less than the cap allows. Even seven bad keepers cannot take a note: the payer's signature is needed. Three silent keepers, or a jammer, stop `Island-final`; nobody loses money by that.

**What the cheats gain** (`tests/gain.rs`, bonds and cap at their smallest, 100 and 200): with three bad keepers -100, with four 0, with five or more as much as they find shops. The value of a note counts against the cap until t2, also when it is paid. Until 22 Dec 2026 it stopped counting with the first certificate and the cap was three bonds: a gang with three keepers fetched its notes back at once and had room for 300 more, each time leaving a second certificate with a shop, for one loss of 300. The price of the repair: an island of the smallest kind passes 200 in one life of its notes (t2), not 300 again and again; larger bonds give a larger cap.

**Who picked the seven.** The payer chooses the island his note is locked to, and one person can register all seven seats. Bonds only put a price on that. So "at most two are bad" is a statement about seven people the payee knows, and the till may show `Island-final` only for an island its owner is a keeper of or has approved by hand. For any other island it must say `Bonded` at best. The wallet keeps this list of approved islands and applies the rule; the crate itself cannot know whom its user knows.

**What a shop can lose:** its goods if it is not online before t2; its share beyond the bond if it took `Bonded` and there were three or more payments; anything with three or more bad keepers.

**What a payer can lose:** a payee can say "it did not work" after getting the signature and still claim. As with cash handed over, there is no fair exchange without a third party.

## Keys and size
Keepers sign with keys of the validator kind (Ed25519 and ML-DSA-65), because five votes travel by radio and a vote only has to hold for the ten days of its note. Payments need wallet keys (ML-DSA-87). A payment is 7,445 bytes, or 4,790 without the payer's public keys for phones that got them with the lock; a vote 3,447; a certificate 16,979; a claim with certificate 31,905; the proof of a lock with 4 witnesses 29,532.

## Kill tests (`tests/sim.rs`, radio simulated, toy signatures)
1,000 payments a run, two bad keepers, 5% of frames lost. "Storm" adds crashes, wrong clocks, splits, jamming and a lost disk.

| | Honest payments final | Within 2 s | Median | 95 of 100 within |
|---|---|---|---|---|
| Calm, Wi-Fi | 100% | 100% | 0.10 s | 0.11 s |
| Calm, Bluetooth, lock known to the keepers | 100% | 97.1% | 0.88 s | 1.7 s |
| Calm, Bluetooth, lock unknown (33 KB proof) | 100% | **0%** | 4.7 s | 9.3 s |
| Calm, Wi-Fi, unknown lock, 100 witnesses | 100% | 97.8% | 1.2 s | 1.7 s |
| Storm, Wi-Fi | 99.2% | **69%** | 0.42 s | 30 s |
| Storm, Bluetooth | 99.5% | **66%** | 1.3 s | 16 s |

- Criterion 1, no double `Island-final` with two bad keepers: held, 3,642 cheating payments in the storm. With three bad keepers the simulator does find doubles (2 in 1,506), so it can see them.
- Criterion 2, no certificate loses to a refund: held.
- Criterion 3, 95% within 2 s: **held on a calm island when the lock is known, failed in the storm and over Bluetooth with an unknown lock.** The storm test stays in the code as failing (ignored, with the reason). So locks and payer keys must reach the keepers beforehand, while the payer still has internet, and an app must be able to wait half a minute.
- Not tested: real phones and radios. The simulated radio has no collisions and no distance.

## Numbers (proposals unless marked)
Owner: note up to 25, bond 5 times, fallback 30 minutes, wallet age 7 days, sync within 24 h.
Proposed: keeper bond at least 100; cap at most 2 bonds; penalty one note; a third of a cheating keeper's bond is lost; t1 up to 7 days, t2 three days later; keeper fee at most 0.5%, paid by the payer when locking, split among the five who signed, returned if no certificate comes; at most 32 claims without a certificate per note.

## Compared
See docs/OFFLINE-COMPARED.md. The worker of beyond-offline has a rule that contains this one as a case ("echo law", docs/INVENTION-OFFLINE.md on branch beyond-offline): with a deposit of 5 notes, 3 voices of 7 are enough. If the owner takes it, it replaces the 30-minute fallback and the unremoved fault above. Nothing of it is built here.

## Open questions for the owner
1. The 30 minutes make the fallback useless for whoever locked in the morning. Keep it (safest), or allow longer with a chip?
2. Must a payee have synced within 24 h for `Island-final` too? Here: no, because the certificate does not depend on it.
3. Keepers: fee or voluntary?
