# Light slips, armed money, the pocket

22 Dec 2026. Makes parts A, B and C of docs/BETTER.md (branch `root-cause`) exact enough to build. The vote it stands on is docs/CHRONOFOLD-VOTE.md (same branch); its rules are quoted here as M1, P1, S3 and so on. Code: `crates/bhram-slip`.
[D] derived here, [O] opinion.

| Part | State |
|---|---|
| Note keys, slip, payee's check, payer's pen, packer's debt | code and tests in the crate; connected to nothing, because the vote does not exist yet |
| Proof for the new notes | circuit in two halves in `bhram-private/src/halves.rs`, text for a second verifier in PRIVATE-SPEC.md section 12. Second verifier: `bhram-verify2`. **The ledger does not take it yet** (3b). The proof of today is unchanged |
| Armed money, public | a BHRAM Script contract for today's network, with the wallet's and the shop's half |
| Armed money inside the pool | not designed beyond section 7.5 |
| Pocket | exact bound, member, payee and settlement in code; the locking and settling transactions are only specified |

Nobody outside has reviewed any of it.

## 1. The idea in five sentences
The payee makes one-time keys for the note he will get, and gives the payer only a blinded name for them. When he spends the note he shows the real name and signs a **slip** of 1,355 bytes with those keys. Members check the slip with hashes, never the proof, and echo it. The payee checks the whole proof himself while the votes come in; he is paid when he has both. In the background every member still checks every raw proof (first half of A); later folded proofs replace that reading (second half). Only then can the new money be spent on.

**The two halves (BUILD-PLAN.md, stages 5 and 8).** Slip, payee's check and packer's debt are the same in both. Only the word "proven" changes: in the first half a payment is proven when a quorum has checked its raw proof, and no forged fold can make money, because there is no fold. That gives the speed. In the second half a folded proof with its second belt does it. That gives the volume. Where this text says "fold", read "check the raw proof in the background" for the first half.

## 2. Keys and formats
`BK(k, m)` is BLAKE3 in keyed mode. `K_x = BLAKE3 derive_key("BHRAM2 <network> note keys v1 x", empty)`, but `K_tag` and `K_tap` use "private pool v2 x" and `K_note` is the pool's own key of today, "private pool v1 note", so that old and new notes can lie in one tree. All numbers little-endian, all lengths fixed. "16" after a hash means its first 16 bytes.

### 2.1 Keys of a note
| Value | How | Bytes | Who knows it |
|---|---|---|---|
| salt | fresh random for every note, **never a counter** | 16 | payee, payer |
| seed of the keys | `BK(w, "note keys " , salt)`, `w` the wallet's secret for this use | 32 | payee |
| `b`, blind | `BK(w, "note blind")`, the same for all notes of the account | 32 | payee |
| `t`, note number | root over 4 one-time keys | 32 | payee; everybody once it is spent |
| `T`, note tag | `BK(K_tag, t, b)` | 32 | payee, payer |

**`b` is guarded like a viewing key.** It cannot spend. But whoever has it, for example from a backup or because he makes proofs for others, can try it on every number that appears and so link the spent notes of the account to their tags. The prover needs it, so the first half is made on the owner's own devices, never by a hired computer.

The payer puts the salt into the sealed note, as the first 16 bytes of the note's blinding `r`; the other 8 are random. `r` need not be secret from the payee, because `T` is already a random secret of the two. So a wallet restored from its 24 words opens its notes, finds the salts, and has all its keys again. A counter would start from zero after a restore and give a tag out twice; the second note on it would be lost (section 6, row 5).

One key for each **version** 0 to 3 of the note. A note freed by the record gets the next version and is signed with the next key. After version 3 there is no key left: a note whose owner quarrelled four times is dead. That is his own doing, and the wallet says so.

### 2.2 The one-time signature
Winternitz with 16-byte hashes and base 16, the building block of SLH-DSA-128, with BLAKE3.

- `tree = BK(seed, "tree")16`, public. `place = key u32, chain u8, step u8, level u8, zeros` (16 bytes).
- Chain step: `BK(K_chain, tree, place, value)16`, 15 steps, 35 chains (32 digits of the digest, 3 of the checksum `sum(15 - digit)`, highest first).
- Leaf: `BK(K_leaf, tree, place, 35 ends)16`. Inner node: `BK(K_node, tree, place, left, right)16`. The top: the same with `K_root`, all 32 bytes.
- Digest: `BK(K_message, salt16, tree, root, key, message)16`. The salt is `BK(seed, "salt", key, message)16`: the same message gives the same bytes, and a payee who helped to write the message cannot prepare two with one digest.

| Signature | Bytes |
|---|---|
| tree | 16 |
| salt | 16 |
| 35 chain values | 560 |
| path, 2 levels | 32 |
| **together** | **624** |

Strength [D]: 128 bits against ordinary computers, category 1 (as SLH-DSA-128) against quantum ones. Weaker than the ML-DSA-65 and SLH-DSA-256 used elsewhere in BHRAM. Enough here [O]: a number is unknown until it is spent, and a forged slip can then only quarrel about a note already on its way.
Work for a member: about 263 one-block hashes for each signature, two signatures for each slip. Not measured.

### 2.3 The payment (the payee, the packer and the folders read it)
| Field | Bytes |
|---|---|
| hash of the genesis document, hash of the rules | 32 + 32 |
| tree | 4 |
| anchor root | 32 |
| note numbers `t_0, t_1` | 64 |
| tap commitments `C_0, C_1` | 64 |
| new note commitments | 64 |
| hashes of the two sealed notes | 64 |
| fee | 8 |
| **together** | **364** |

`payment id = BK(K_payment, those bytes)`. The second half of the proof is made for it. The first half is made before the payment is known and does not name it; the id covers all that the first half says. Beside it travel the two halves (about 293 KB, TAP-PROOF.md) and the sealed notes.
Shielding and unshielding are not payments of this kind; they go through blocks.

### 2.4 The slip (all that members read)
| Field | Bytes |
|---|---|
| format = 1 | 1 |
| payment id | 32 |
| last epoch | 8 |
| twice: note number, version, signature | 2 x (32 + 1 + 624) |
| **together** | **1,355** |

`slip id = BK(K_slip, format, payment id, last epoch, t_0, version_0, t_1, version_1)`. The owner signs it, members echo it, the count is about it. Two slips are **rivals** if they share a note number in the same version and have different slip ids. The same payment with another last epoch is a rival of itself.
Always two notes, one of them a dummy of value 0 if the payer has only one. The dummy has real keys and signs too, so nobody sees which it is.
A slip lives at most 144 epochs (24 hours of ten-minute epochs). Members refuse one that asks for more.

**What the slip does not show to a member who does not hold the payment:** the fee, and whether anything is true. He learns: two numbers never seen before, a payment id, a time limit.

## 3. The circuit
The exact text is PRIVATE-SPEC.md section 12. In short:

**A, made ahead** (public: root, `t_i`, `C_i`), for each spent note `i`:
1. `T_i = BK(K_tag, t_i, b)`, with **one `b` for both notes**;
2. `cm_i = BK(K_note, T_i, v_i, r_i)`, `v_i < 2^49`;
3. `v_i = 0`, or `cm_i` is a leaf under the root;
4. `C_i = BK(K_tap, b, v_i, s_i)`, `s_i` 24 fresh random bytes.

**B, at the tap** (public: `C_i`, the new commitments, value in, value out, context):
5. the same `C_i`; 6. the new notes, `v'_j < 2^49`; 7. `v_0 + v_1 + value in = v'_0 + v'_1 + value out`.

**Statement, one text for everybody:** kind 2 of PRIVATE-SPEC.md section 1a, 212 bytes. A and B together prove it if their `C_i` are equal. `Payment::statement` makes the bytes.

**What changes against today's pool.** The tag stands where the owner stood. The nullifier *is* `t`: no nullifier key, no position in it. Each input needs 2 + 28 hashes and the tap commitment, 31 slots; today it is 3 + 28, and would be 32 with the tap commitment. The spending key leaves the circuit: who may spend is decided by the one-time signature under `t`.

**The tap commitment (fault 7.1 of FOLD-CHOICE.md).** The key is fixed and public and the secret stands in the message, as repaired in TAP-PROOF.md. The secret is now `b` instead of `ask`. Different `(b, v, s)` with equal `C` is an ordinary collision. A copied cache without `b` cannot make a B, and without the seed it cannot sign a slip.

**Size.** 62 of the 64 slots of today for A (tag, note, tap and 28 levels for each note), 4 slots for B. BUILD-PLAN.md expected 128 slots; that is not needed.

**Why position may leave the nullifier.** Today it stops somebody from paying you a note that cancels another. Here two notes on one tag do cancel each other, so the payee must use a tag once and count one note for it (`tag_used`). He makes the tags himself, so he can.

**The proof alone never marks a number as spent.** Anybody who has seen your `t` can make a dummy note `BK(K_tag, t, own b)` of value 0 and prove a payment with your number. What he cannot make is the slip. So folders and blocks take a payment only together with a valid count, and the count only covers signed slips.

**One owner per payment (W3)** is forced by A: `b` belongs to the account and stands once in the table. The wallet always did it this way, so nothing changes for users. (Two people who share a secret on purpose count as one owner, as with a shared key.)

**Notes on fixed addresses.** To pay somebody who cannot make a tag at that moment, the payer uses today's note and nullifier. Members then have no key in the nullifier and must read the whole proof: the slow way, as today.

## 3b. The ledger rule (switched off)
`crates/bhram-private/src/pay.rs`, transaction kind 36, agreed with branch `votenode`. The body is the payment (364), last epoch (8), two versions (1 each) and the two sealed notes. Beside it, outside the id: both signatures and both proof halves, about 293 KB. The vote's id for it is the slip id, not the transaction hash.
1. **Booked** as soon as a valid count exists. The numbers are spent. This is never refused, and **no money moves, not even the fee**: a slip does not show whether its notes exist, and a fee for invented notes would come out of everybody else's money.
2. **Proven** when anybody brings the proof, then or later: both verifiers on both halves; then the new notes enter the tree and the fee leaves the pool. The root is looked up in step 1, so the proof may come after the root has left the window.

A payment without a good proof stays booked and makes nothing. A payment for another chain, under other rules, with an unknown root or a wrong fee is booked (if members were careless enough to vote for it) and marked as one that can never make notes.
**Both verifiers** decide, in the wallet and in the ledger, as for the old proof (`second::verify_halves`). The second one was written by somebody else from PRIVATE-SPEC.md section 12 alone.
**Still switched off:** the pool does not name kind 36. Missing are the count from the vote; `MAX_MODULE_PROOF_BYTES` from 212,992 to 328,936; a dispute transaction for kind 2 (today's covers kind 1 only), so that a disagreement of the verifiers stops the pool; then the kind in the pool's list and a new pool version.

**Wallet** (`onetime.rs`): `Request` (tag, salt, address) is what a payee gives; `PoolWallet::prepare` makes the first half; `pay` makes the second and signs with the pen, last of all. **A viewing key alone does not see the new notes**: a note's number comes from its signing keys. Two notes on one tag: the wallet counts the dearer one only.

## 4. States

### Payer
| State | What happens | Next |
|---|---|---|
| **Asked** | has tag, salt, amount; chooses two notes that an anchor contains | makes B, the payment, the slip draft: *Written* |
| **Written** | the pen writes (number, version) -> slip id to disk, then signs | sends: *Sent* |
| **Sent** | payment, proof and offer go to the payee; slip and proof to a packer; the slip alone to a second packer | count: *Final*. After a crash: the same bytes again |
| **Final** | a valid count exists; change waits for its anchor | record says *spent*: *Done* |
| **Ran out** | last epoch over without a count | record holds it a week, then version + 1: *Asked* |

A pen signs one slip for each version, ever. If the disk refuses the entry, nothing is signed.

### Payee
| State | What happens | Next |
|---|---|---|
| **Offered** | gave a fresh tag, waits | payment, offer, slip: checks below; refused, or *Checking* |
| **Checking** | checks the proof on his own device, gathers votes | both good: *Paid*. Bad proof: *Refused* for good. A bad count is only no count |
| **Paid** | shows "paid", hands the count to several members (P4), keeps proof and count | anchor contains the note: *Spendable* |
| **Spendable** | ordinary note | |

Checks before he waits: rules as asked; amount as asked; the commitment opens to his tag; the tag never carried money; the slip names exactly this payment and its notes in order; the slip has not run out; both signatures.
**Between *Paid* and *Spendable* he cannot pay on.** The app says "final, can be spent in a moment", not "available". Handing on the unfolded proof would work, but shows him the previous payment's proof and numbers, then the next payee, and so on (fault 7.3). It is not offered. Later perhaps: a fresh proof over the old one.

### Member
| Step | Rule |
|---|---|
| packet arrives | packer within his share? else drop |
| slip | form, life of at most 144 epochs, two signatures; then rules M1 to M7 with the slip id. The book key is (number, version) |
| vote | says nothing about the proof |
| report | as S1. A slip that is only held needs no proof |
| fold | takes payment, proof and count; checks all three; folds; a quorum signs the root |

M5 (a payment on a payment) falls away for slips: every input is in an anchor, and an anchor contains only *spent* payments.

### Packer
| State | What happens | Next |
|---|---|---|
| **Got** | slip, payment, proof | checks all of it: drops, or *Owes* |
| **Owes** | packs the slip; it counts against his share | proof folded, or slip struck by a record: *Free*. Grace over: *Late* |
| **Late** | he pays the fixed price; the slip goes on filling his share | proof folded: *Free* |

Share = `floor(room x his bond / all bonds)` slips without proof. Room and grace are constants still to be set with the folding speed. A packer who packs unread rubbish fills his own share and nobody else's.
The fee of a payment that never shows up is unknown, because the slip does not carry it. So *Late* costs a fixed price for each slip. It is taken only when a quorum has said "no proof here" in a record after the grace: slow members must not cost an honest packer money. The rule text is with the vote (branch `root-cause`); `Proofs` names who is late and takes nothing.

## 5. Failures
| What fails | What happens |
|---|---|
| Packer is silent at once | the payer's second packer, or every member directly (W2). No rule needs a packer |
| Packer packs, then keeps the proof | the payee has it. **Anybody who holds the proof may hand it in**: payee, payer, second packer, stranger. `Proofs::proven` does not ask who. The payee's wallet does it by itself when the grace is half over |
| Payee loses his phone after *Paid* | the count is with members (P4); the note is on the chain once anybody hands in the proof; the 24 words find it. If nobody else kept the proof, the payer still has it |
| Nobody has the proof any more | the money is stuck: spent for the payer, never born for the payee. So the payee's app stores payment and proof before it says "paid" |
| Folding falls behind | payments stay final and quick; new money waits longer. A block can take a raw proof |
| Payer's phone dies after signing | same bytes from disk |
| Payer restores from 24 words | he knows his notes, not his open slips. He asks a quorum for his numbers and finishes a held payment. Or he waits until a record more than 144 epochs after his first look exists. **The 1,440 blocks of the ledger (about 36 minutes) do not cover a slip.** The asking is not written yet |
| No records for a long time | epochs get longer, so slips live longer by the clock. Payments go on (C3). The restored wallet must count epochs, never hours |
| A third or more silent | no new counts. The pocket (section 8), island and offline notes |

## 6. Attacks
| # | Attack | Answer |
|---|---|---|
| 1 | Quarrel with a stranger's note, once its number is seen | no slip without his one-time key |
| 2 | Pay twice | Lemma 1 of the vote. The two slips are signed evidence against the payer |
| 3 | Two crooks make a "final" payment without value | the proof fails, no anchor takes it, an honest payee never says "paid". It costs the packer his share |
| 4 | Proof valid for the payee, not for the folder | both must run the same check on the same 364 bytes. One function, called twice. Until the fold has its second belt, every member still reads raw proofs (BUILD-PLAN stage 8) and only speed is won, not volume |
| 5 | Payer pays twice on one tag, or two payers get the same tag | the payee counts one note for a tag; a second payer's note is refused (`TagUsed`). The app never shows the same tag twice |
| 6 | Payer changes payment or time limit after the vote | both are inside the slip id |
| 7 | Payee prepares two payments with one digest | the salt is the signer's |
| 8 | Payer signs two messages with one key | others may forge under that key: his own note, that version, only |
| 9 | Somebody changes the tag on its way to the payer | then the payer pays the attacker. Phones that meet use the session of the offline part; for remote payees the tag must come over a channel that proves the payee |
| 10 | Rubbish slips | section 4, packer |
| 11 | A quantum computer reads keys | there are only hashes in slip and note keys |

## 7. Armed money
Contract: `crates/bhram-slip/contracts/armed.bhs`.

### 7.1 How it works
1. The customer walks in. The wallet makes up to 24 secrets and locks a pot, say 50 BHRAM, in the contract: payer, shop, grain (smallest step, say 0.01), hash of each secret, end.
2. The shop sees the contract final on the chain. This is the only wait, and it is over before the tap.
3. At the tap the payer signs the price **by showing secrets**: the `i`-th is worth `2^i` grains. 5 grains = secrets 0 and 2. The shop hashes them and compares. No network.
4. The shop calls `collect`: it gets what was shown, the payer the rest, in one step.

| Message at the tap | Bytes |
|---|---|
| contract id, grains | 36 |
| one secret for each set bit | 32 each, at most 24 |
| **at most** | **804** |

**Why secrets and not a signature.** BHRAM Script knows who signed the transaction, but cannot check a signature over other data. It can hash. A shop can leave a secret out, which only lowers its own take; it cannot make one up. So no checksum is needed, and there is nothing for a quantum computer.
The largest pot is `2^24 - 1` grains: 167,772.15 BHRAM at a grain of 0.01.

### 7.2 Actions
| Action | Who | When | Effect |
|---|---|---|---|
| `create` | payer | end at most 7 days away | pot locked |
| `collect(shown)` | shop | before the end | shown sum to the shop, rest to the payer, closed |
| `release` | shop | any time | all to the payer, closed |
| `give_back` | anybody | after the end | all to the payer, closed |

### 7.3 States
Payer: *Arming -> Armed -> Promised(n)* (written to disk first) *-> Closed*. A second, different amount is never signed for the same contract: 4 and 3 together would show 7. If the till was wrong, the shop collects less by leaving secrets out, or releases and both begin again.
Shop: *Seen final -> Promise checked -> Collected*. It takes no promise within one hour of the end, and collects at once when it has a network.

### 7.4 Attacks
| Attack | Answer |
|---|---|
| Payer shows two amounts and hands in the smaller | only the shop can collect |
| Payer uses the money elsewhere | it is in the contract |
| Shop takes more | secrets it has not seen; promises in the contract are checked by the network |
| Shop does nothing | the payer gets all back after the end. **Until then his pot is locked**; a spiteful shop can do that for up to 7 days. The wallet proposes 2 hours |
| Shop offline past the end | the shop loses its claim. That is why the margin exists, and the app must warn |
| Somebody listens at the tap | the secrets are worth something to the shop only |
| Payer restored from 24 words signs again | the contract is on the chain; the wallet must not promise on a contract it finds armed after a restore, only ask the shop to release it or wait for the end |
| Shop shows a false key when the customer walks in | as with every address: the app shows the name behind the key |

### 7.5 Privacy
Today everything here is public: payer, shop, pot, price, time. That is worse than a private payment, and the app has to say so. Inside the pool it would need notes with a second lock (this shop or, after a time, the payer) and an amount that opens in a proof made by the shop. Not designed.

## 8. The pocket
### 8.1 The bound
Weights are whole numbers. `W` all bonds of the list, `B = floor((W-1)/3)` the largest crooked weight that is less than a third, `N` the weight a payee asks for, `D` the cover.

    c = floor( D (N - B) / (W - B) )

is what each member signs in all from this pocket. `N <= B` is refused: crooks alone could sign.

**Never more than `D` is accepted [D].** Let the crooked weight be `x <= B`. An accepted payment has honest signatures of weight at least `N - x`. Honest members sign at most `c (W - x)` in all. So accepted `<= c (W - x)/(N - x)`. This grows with `x` because `N <= W`, so it is at most `c (W - B)/(N - B) <= D`. ∎ It holds for any cut of the network, any order, any number of copies of the owner's phone, and with an owner who signs whatever he likes.
Rounding is always down, products are taken in 128 bits, and nothing can overflow.

### 8.2 Formats
| Terms, locked in a block | | Payment | Bytes |
|---|---|---|---|
| owner | root over 64 one-time keys | pocket id | 32 |
| list | epoch of the one member list that counts | number of the key | 1 |
| `D, W, N`, last hour | u64 each | payee's note tag | 32 |
| | | value | 8 |
| pocket id | hash of these | signature, path of 6 | 688 |
| | | **together** | **761** |

A member's answer is an ordinary signature over the payment's id; its form belongs to the vote.
**`N` is fixed with the cover, not chosen by each payee.** With two different `N` on one cover the members would sign for the larger `c`, and the payee with the smaller `N` would not be covered.

### 8.3 States
Owner: *Locked -> Spending* (up to 64 payments, sum up to `c`) *-> Closing -> Settled*.
Member, for each pocket: what is left of `c`, and the payments signed. Same payment again: signs again, costs nothing. On disk before he signs; a lost disk means a new vote key (M4), and the new key is not in the pocket's list.
Payee: checks the terms in a final block, the owner's signature, and signatures of different members *of that list* with weight `N`. He hands them in when records run again.
**The end, closing and punishment are those of docs/POCKET.md** (branch `root-cause`, checked by machine in small networks): a last hour at most 3 days after opening, by everybody's own clock; quick closing with reports of weight at least `W + B - N + 1`; slow closing 7 days and 900 records after the last hour. In code: `Terms::may_open`, `Terms::quick_close`, `Signed::report`, and the clock in `PocketPayment::check`.

### 8.4 Limits
- The cover must be locked before the trouble, and is not refilled while no record can be made.
- One list only. Two lists would mean two times `c`. Lists change only with a record, so while the pocket is needed its list stays. When records run again and the list has changed, the pocket is closed and a new one locked.
- Bonds are not locked for a pocket. They leave seven days after the last use of the list, and a pocket ends within three, so about four days are left for evidence.
- The same `c` is spent faster if payments reach only some members: the bound is for safety; it does not promise that the owner can spend `c` in pieces when members see different ones.
- Not private: payments of one pocket belong together, and members see their values.

## 9. What was tested, what is open
The tests are listed in the crate (`tests/slip.rs`, `tests/armed.rs`, `tests/pocket.rs`, and beside the modules). They cover: every byte of a slip and signature changed; the pen after a crash and with a broken disk; every refusal of the payee; proof and count in both orders; packer over his share, silent, late; the contract's own five tests; 300 random pots where wallet, shop and contract must agree to the unit; the pocket bound over all 64-bit numbers and every way of signing with 6 members.
**Run.** The slip, armed and pocket tests pass (PC, 22 Dec). Of the circuit (cloud computer, release build, 23 Dec): all 20 tests pass. They change every cell of both tables and find that each of the 787 and 653 constraints is needed. The text of PRIVATE-SPEC.md section 12, followed by a separate Python program of the same author, gives the same answer as the program on all 172 vectors. Program and second verifier also give the same answer, reason included, on 3,064 changed bytes. Asking, paying, booking and proving pass with both verifiers in wallet and ledger rule (`pay/tests.rs`). Measured there: first half 2.0 s and 157 KB, tap half 0.10 s and 136 KB, checking both 11 ms, 101.8 and 103.1 bits by the bound of 2020 (by unique decoding alone 54.4 and 50.2: B is weaker there, PRIVATE-SPEC.md 12.4). Not run: a phone, the contract on a running network, the contract under `bhram-script prove`.

Open, in this order:
1. The vote (branch `vote`). A slip is worth nothing without it.
2. Machine check of the slip rules together with the vote. BETTER.md asks for it before this is switched on.
3. What 3b lists before kind 36 is switched on; then an outside review.
4. Second belt for the fold, before members stop reading raw proofs.
5. Late price, room and grace as numbers, from the measured speed of checking.
6. Question to a quorum after a restore.
7. Armed money inside the pool.
