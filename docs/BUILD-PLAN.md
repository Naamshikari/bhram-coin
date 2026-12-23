# Build plan: from the present engine to the vote

22 Dec 2026. The rules are in CHRONOFOLD-VOTE.md, the ideas A (light slips), B (armed money), C (pocket) in BETTER.md. File names refer to `main` at 531b9ec. Nothing here is built.
**Decided:** the coordinator reports the owner's plain yes (22 Dec, 19:31) to the vote in place of the lottery, with A, B and C. With the lottery go drand, the quantum beacon slot and the quantum-safe lottery work (checklist 5, 6, 7, 40), which he once chose; he should be told that in one sentence.

## What must be in the first version
Things that later cannot be added without moving everybody's money or every member at once:

| In the first version | Why now |
|---|---|
| **Vote with room for all:** epoch, member's time, stream heads echoed, exception bits, **a second row of heads "checked"** (A), a slot for the pocket (C) | one vote format for good |
| **Version number in every slip**, payment id over notes, versions, outputs, fee, network | the freed note |
| **Vote key apart from the bond key**, new after a lost disk, list from the record two epochs back | rule M4 |
| **New private note** with `T = H(t, b)`, unique `rho`, no position in the nullifier; the old kind stays for payments to a fixed address | A, and any later proof system can prove the same note |
| **Blocks take an owned note only with its valid count** | else a block and a vote can spend the same note |
| Reserved kinds: armed lock (B), cover (C), folded anchor (A) | no change of format later |

**A comes in two halves.** *First half, first version:* members vote on the slip alone, the payee checks the raw proof, and in the background **every member still checks every raw proof**; only then do the outputs enter the anchor. That already brings the private payment to the time of a public one, and a forged fold cannot make money, because there is no fold. *Second half, stage 8:* the fold replaces the reading. Only that brings the volume (2 a second to 184 at 100 members and 423 at 10,000, on 20 Mbit/s; TRAFFIC.md).
**No handing on of unfolded proofs** in the first version: it shows the earlier payment to the next payee (FOLD-CHOICE 7.3). New money waits for the anchor, which members sign as soon as they have checked. That takes seconds at low load; it is a vote, no block.
B and C come after the vote works; they need formats now and nothing else.

## Stages
Each stage ends with its gate. The old path is removed in the same stage that replaces it, no switch left behind.

| # | Work | Replaces | Gate |
|---|---|---|---|
| **1** | New crate `bhram-vote`: book, echo rules M1-M6, count C1/C3, fresh votes P3, report, record S1-S3, week, member lists by weight. No network, no clock, no disk of its own | nothing yet | the checker's rules and this crate give the same answer on every state of the small cases (differential test against `joined.rs`); each of the 17 planted faults, put into the crate, fails a test |
| **2** | Ledger: record in a block, versions, weights of all bonds, owned notes only with a count, evidence of two votes, new vote keys | `bhram-ledger/src/seats.rs`, `outside.rs`, the draw in `closing.rs`, `DRAW_MS`; `bhram-consensus/src/drand.rs`; `tests/lottery.rs`. Leader chains (`bhram-core/src/chain.rs`) stay: leaders of blocks and the offline numbers use the internal beacon | supply equation on every block; all present ledger tests except the lottery; a block with an owned note and no count is refused |
| **3** | Node: streams, packets, votes every 50 ms, counting, write-before-sign journal, report and record; wallet accepts on a count | `bhram-node/src/pool.rs` for owned payments (it stays for block matters), waiting for a block in `bhram-wallet`; new messages in `bhram-net/src/wire.rs`; `bhram-counter` gives the disk check of M4 | seven computers: stop all blocks, payments go on; two off, still paid; one day of double signing at the epoch change with members leaving, no double payment; a disk restored, no double vote; freed after a (shortened) week |
| **4** | Zones: every member re-computes steps and signs the root; root in a block | the trust in witnesses in `bhram-zones/src/main_side.rs`, `zone_side.rs`, `records.rs` | five of seven witnesses lie: nothing stolen; data held back: users leave with their money |
| **5** | Pool version 3: new note, light slip, proof in two halves, payee checks, anchor by votes, first half of A | circuit, note and nullifier in `bhram-private` (`circuit.rs`, `trace.rs`, `body.rs`, `state.rs`, `wallet.rs`); the 15 proofs per block; vectors; `bhram-verify2` follows from the text only | both verifiers agree on good and damaged proofs; rubbish slips cannot lock a stranger's note; private payment timed on a real phone |
| **6** | **C, pocket** and **B, armed money** | in `bhram-offline` the cover rule becomes common to both; armed lock new in `bhram-core/src/lock.rs` | C: own machine check first; half of seven computers off, small payments go on, never more accepted than covered. B: paid at the tap with the net cut |
| **7** | More than 100 members: counters by region, secret dice, public dice | raw votes to everybody | 1,000 and 10,000 simulated members over real distances; lying counters |
| **8** | Second half of A: fold in the BLAKE3 binary-field system (branch `fold`) | background reading of all raw proofs by all | below |
| **9** | Eras, archives; attack teams on everything | full history of marks | no old note spent twice, disk stays level; findings fixed and attacked again |

Stages 1 to 3 are one line of work and come first. 4 and 5 can run beside each other after 3. 6 needs only 3. **A first real release needs 1 to 5.**

## Stage 8: when a forged fold would make money
FOLD-CHOICE.md is right: with the full A the fold carries the whole pool. So the switch needs all of these, and otherwise the first half simply stays:
1. sized by the reviewed bound (270 kB form), reviewed outside;
2. **a second belt:** besides the fold, each raw proof is read natively by a group of members drawn by the beacon of the next record (so that nobody can try packets until the group suits him), with both verifiers; three quarters of 40 must sign. If a third of all is crooked, a false proof passes this belt about once in ten million tries, *and* needs a forged fold as well. At 1,000 members it costs 4% of the present reading;
3. every raw proof checked natively by both verifiers, by the payee and by at least one packer whose bond stands for it; raw proofs kept until the final proof passed both verifiers natively; a disagreement stops the pool only;
4. taking money out of the pool in blocks with the present ceiling: never more than went in, and a daily limit;
5. records that bind layer and range, so that no proof can be its own ancestor (FOLD-CHOICE 7.5); the fold circuit and both verifiers check one statement and refuse in the same order.
What remains: false money *inside* the pool would not be seen from outside until it tries to leave. That is so today too, if the pool proof is broken.

## Faults of others that this plan takes in
- FOLD-CHOICE 7.1: the tap commitment under a **fixed public key**, in stage 5.
- FOLD-CHOICE 7.2 (paying twice after a restore): with the vote, a restored wallet asks the members which of its notes are held or spent (note numbers through Tor), finishes that payment and only then pays again. A payment never expires by height here, so asking replaces waiting. The answer counts only from a quorum, all from one epoch.
- Notes that two people may spend (recovery key, time limit, shared contract) are not "owned" and go through blocks.

## What an engineer needs to start stage 1
1. Read CHRONOFOLD-VOTE.md sections 3 to 6, then `docs/models/joined.rs` functions `can_echo`, `valid`, `steps` (rules), `fault` (what must never happen).
2. Interface of the crate, all pure functions over a state that the caller stores:
   - `echo(book, record?, slip, now) -> Echoed | Refused(reason)`; the caller writes the book before the vote leaves
   - `report(book) -> Report`, after which `echo` for that epoch refuses
   - `count(votes, list_e, list_before, record, now) -> Valid(C1|C3) | NotYet | Refused`
   - `close(record_before, reports, shown_counts, time) -> Record` (hold, spend, strike, free)
   - `rejoin(bond_key, new_vote_key)`
3. Types first: `Epoch(u64)`, `NoteRef { number: [u8;32], version: u32 }`, `Vote`, `Report`, `Record`; canonical encoding as in `bhram-core/src/encoding.rs`; integer weights, quorum as `3*w > 2*total` in `u128`.
4. Set by the rules, not free: epoch 10 minutes, day 24 h, week 7 days and at least 900 records from record `h+2`, vote ML-DSA-65 with Ed25519.
5. **Kernel code** (CHRONOFOLD-VOTE.md, 7b): this crate decides what is final and will never change by vote. No dependencies beyond hashing, signatures and encoding; what a correct payment is comes in through one trait, `Rules::check(slip) -> Notes, Outputs, Fee`. A held payment keeps the rules it was made under.
6. Every payment has a last epoch; `close` frees one that ran out like a quarrelled one.
7. Base: `main`. Branch `vote`. The only other owner of these files is the chain worker.

**Open before stage 3:** how records of hundreds of thousands of payments fit into a block (plan: stream heads plus the held notes, not a list); the size of ML-DSA votes at a few hundred members; who pays for packets.
**Open before stage 5:** the new note doubles the circuit from 64 to 128 slots (about twice the wallet's work) in the present proof system.
