# Everything that was decided, and its proof

Owner's order, 22 Dec 2026: every item is built to its best form, none is postponed, forgotten or left half connected. An item is done only when the proof column names a passing test or measurement on `main` and a second person (not its author) has checked it. The release is blocked while any row is open. Status: open, building, built (author's tests), checked (independent), blocked (with the reason).

| # | Item | Where | Status | Proof |
|---|---|---|---|---|
| 1 | Supply cap, 3.69% emission, 50/10/40 fees, 80/20 pool, n/7 below seven | ledger | built | |
| 2 | BFT finality 1 to 2 s, up to 100 validators, blocks as record | consensus | building | |
| 3 | 7 processes: 2 killed continue, 3 killed stop safely and resume | node | built | nodes 346de0e, new keys, private and offline modules in: `bhram devnet --check` and the long seven-validator test pass; repeat with contracts module and pool version 2 |
| 4 | New node syncs to the same state root | node | built | same run, step 6 |
| 5 | Daily lottery of 100 by stake, internal beacon | ledger | building | C4: 25% of bonds can stop a drawn chain about every 18 days; remedy being compared |
| 6 | drand input to the lottery | ledger | open | |
| 7 | Quantum beacon slot, on when a live source is proven | ledger | building | |
| 8 | Slashing, bonds, evidence, no framing | ledger | building | open fault: a validator restored from an old backup can sign two votes (seed 1000019) |
| 9 | Zones with main-stake security and reserve | zones | building | BLOCKER C1: 5 of 7 zone witnesses can sign a false history and empty the reserve without penalty |
| 10 | Old commits pruned, size measured | ledger, node | building | |
| 11 | Wallet keys Ed25519 + ML-DSA-87, SLH-DSA backup, 7-day cancellable recovery | core, wallet | building | |
| 12 | 24 words, encrypted file, split backup, light client | wallet | built | |
| 13 | Agent budgets | script, wallet | built | |
| 14 | Private pool: shield, transfer, unshield, turnstile | private | built | design check found no break; 101.8 proven bits by the 2020 bound, proof 158 KB, 1.5 s and 288 MB; ledger test open until the new core is in |
| 15 | Private payments authorised by the proof | private | building | |
| 16 | Second independent proof verifier | verify2, private | built | private 8869083: every proof needs both; same answer and reason on 67 vectors, 8,099 damaged proofs, 5 double faults; a disagreement goes on the chain and stops only the private pool. Merge into the node open |
| 17 | Proof compression per epoch | fold | building | fold 6e61330: a compressed proof is checked inside a circuit; tree node waits for the choice of hash (owner), which waits for the online design |
| 18 | Versioned slot for lattice folding | fold | building | |
| 19 | Offline cash: the owner's ten points | offline | building | |
| 20 | Chip tier with real attestation | offline, phone | building | |
| 21 | 30 min without chip, 6 h half-life with chip, one hop | offline | building | |
| 22 | Light-speed distance check | offline, phone | building | |
| 23 | Self-naming note | selfname | building | BLOCKERS from the design check: (a) a claim is not signed by the payee, anyone can take it; (b) the refund commitment is never proven to equal the note's value; (c) after a flag, forged claims can dilute the harmed payout |
| 24 | Island note | island | building | |
| 25 | BHRAM Script language, people's programs on from day one | lang | building | |
| 26 | Dormant safe, cycle clearing | lang | open | |
| 27 | Peer network: node to node, no central server | net | built | nodes 346de0e: two computers in one home link in ~1 s without an address (network namespaces, not real Wi-Fi) |
| 28 | Adaptive (fungal) links with eclipse protection | net | open | |
| 29 | Stem routing | net | open | |
| 30 | Tor and Nym routes in the apps | privnet | building | 4223238: work inside own test networks; real networks and app wiring open |
| 31 | Faucet with limits, impossible in a mainnet build | core | built | |
| 32 | Website, network explorer, web wallet | web | building | |
| 33 | Desktop app Windows, macOS (DMG), Linux | desktop | building | |
| 34 | Phone app iPhone and Android: wallet, offline, chip, radios | phone | open | |
| 35 | Visual identity and motion at studio level, one system everywhere | design | building | |
| 36 | GitHub builds all installers | desktop | building | |
| 37 | Independent attack review of every crate | review | open | |
| 38 | First coin without a faucet: the paper's rule (named starting keys, no bond below 100,000 minted, ends by itself at 1,000,000) | ledger | open | |
| 39 | Old code removed from the PC after his yes on the list | coordinator | open | |
| 40 | Lottery randomness safe against quantum computers (hash-chain reveals in place of the Ristretto VRF) | core, ledger | open | |
| 41 | Emergency lock (canary proof of both breaks, or 2/3 validator vote with 24 h notice): only the backup key signs | core, ledger | open | owner said yes 22 Dec |
| 42 | Recovery wait, takeover and cancel in the ledger; private and offline notes of a recovered wallet | ledger, private, offline | building | |

## Website rule
The site describes the finished product in full: no "not built yet", "demo", "test" or "no value" labels. In return the public build is blocked until every feature it describes is `checked` here, so that what it says is true on the day it is published. It never promises price, profit or safety beyond the evidence. The network name shown in the apps comes from the node.

## Order of work (owner, 22 Dec)
Build first at normal effort. The deepest effort is kept for: reading the whole system for faults and loopholes, and the next round of invention. Reviewers never review their own work, and a finding counts only with a running example.
Agreed 22 Dec: a small design check at the deepest effort in the middle (private proof, both inventions, consensus), then six attack teams at the end (forge coins, steal, stop the network, break privacy, cheat offline, break the language), fixes, the same attacks again, then the invention round.

## North star (owner, 22 Dec, 03:31)
Two things matter above all: money that works without internet, solved as far as physics allows; and online, a technology people will name decades later as the step after the blockchain. Measures, all to be proven by experiment: (1) more participants make it faster, not slower; (2) nobody stores or replays history; (3) a phone checks its money by itself in about a second; (4) no part falls to quantum computers; (5) payments continue when the network is cut into pieces, and the pieces join again without loss.

Online and offline carry equal weight (owner, 03:46). Security is a goal of its own: list every attack that works on Bitcoin (majority of hash power, reorganisation, quantum break of keys, public payments, lost keys) and show for each, by test or proof, what happens here, including where Bitcoin stays stronger (age, spread of members, years under attack).
Open problem, no design yet: people price things in stable money, BHRAM's price would move.

Owner, 22 Dec, 04:46: no pauses, and no patch where a real solution exists. Bound to reach: nobody below one third of all bonded weight can stop or break payments, not by luck of a draw either; zones inherit the whole network's security. Six-hour redraw and the zone court are kept only as fallbacks. For every open problem: look for the solution that removes the problem before one that limits it.

## Ideas for later
- AI on the network: docs/ideas/AI-SWARM.md (owner: later, not now, not to be lost)

## Standing order of the owner, 22 Dec, 10:04
"All of it complete, A to Z. Do not stop until it is done." Stages: (1) join chain, node, wallet, app, new look: BHRAM on his PC; (2) finish the parts: 1-second voting replaces draw and zone witnesses (after comparison and his yes), private second verifier wired in, compression tree, offline notes, phones, web, Tor and Nym; (3) long tests on GitHub and real internet; (4) six attack teams at the deepest effort, fixes, the same attacks again, outside look by Grok; (5) launch preparation. At most six workers at a time.

Owner, 22 Dec, 10:06: one final message only when everything on the list is built, tested, attacked and fixed, and every installer is ready so that the network can be started. That message may not say "this is left, we upgrade later". Best technology in every part, or our own where none is good enough. The first trial installer is skipped; he gets the complete one. Before that message is sent: every row above is `checked`, or the row needs a person or device outside and he was told so in advance (audit, lawyer, certificates, his phones and Mac).

Open design point, 22 Dec: how a stopped private pool or any rule is renewed. There is no upgrade mechanism in the ledger; restarting the pool needs a higher pool version. Needs a design and the owner's yes.

Owner's answers, 22 Dec, about 17:10: a note signed twice is freed after one week of public notice; private payments: the more private way (proof in two halves). Replacing the lottery: he asked for new, unheard-of technology, no plain yes yet. How new rules arrive (docs/UPGRADES.md): wants it explained first. Compression hash: not asked again yet.

22 Dec evening. Compression: docs/FOLD-CHOICE.md (branch fold): BLAKE3 only, binary fields, after public note 000012; Plonky3 tree and Poseidon2 dropped as plan; stage 1 (measure) runs, stages 2-3 need the owner's yes. Fault found: a wallet restored from its words can pay twice privately; fix in work. Tor and Nym wired (privnet d3cf840); real networks still to be tried from the owner's PC.

## Owner's yes, 22 Dec, 19:31 ("yes, all")
Decided: (a) joined voting design in place of the daily lottery, once its machine check passes; with light slips, armed money, pocket; (b) new rules carry a proof / law kernel, nobody pushes; (c) app switch "let others reach my node by Tor or Nym", off at first; (d) all five inventions of docs/research/FRONTIER.md: 1 law kernel, 3 safe by default, 4 canary traps, 5 paid checking before launch; 2 balance swap (stable value) last and tested apart, no promise of price.
New rows: 86 law kernel and upgrades · 87 balance swap · 88 safe by default (pocket, 24 h safe, 30 min for large first payments, heirs) · 89 canary traps stop a module · 90 paid checking duty · 91 Tor/Nym switch · 92 expiry, randomness, caches (harden).
Queue, as workers get free (six at a time): law kernel + traps + checking duty in the ledger; vote and zones after the check; safe by default in wallet and app; phones and web on the new network; Lean proof of the vote rules; balance swap; then long tests and the six attack teams.

Owner's idea, 22 Dec, 19:32: "make each coin in pieces that everybody holds, checked by randomness, so a fake shows." Forged coins are already refused (every node checks proof and supply). Use it for row 90 with storage: old records and proofs are cut into coded pieces spread over all nodes (any third restores all), and the paid checking duty asks random nodes for random pieces. Pieces must tell nothing about owners. Design with the checking duty.

## Evening of 22 Dec: decisions and state (20:20)
- Owner: full build of proof compression, two checkers, raw proofs kept (20:00). GitHub runner on his PC dropped; heavy tests run there through claude-work\queue (pcjob.sh writes the jobs).
- Attack reviews of our own code: ATTACK-APP (24, branch appfix), ATTACK-NETWORK (7, netfix), ATTACK-PRIVATE (12, privfix), ATTACK-LEDGER (12, ledgerfix), ATTACK-LANG (waits). Every finding is closed with a test before the installers.
- Windows PC, main 9bf45c7: chain, private, offline and wallet tests pass; node tests network and trouble do not compile on Windows (Node::stop), fix with the integration engineer.
- Balance swap: designed, verdict "not now" (no market price, thin market at the end, probably a regulated derivative). Owner decides.
- Outside review (Grok), second round: hand/GROK-ROUND2.md; no break of vote, pocket, tap proof.

## 23 Dec, 01:25
- ATTACK-NETWORK was incomplete (its author said so himself): a second, independent review of consensus messages, relaying, sync, restart, final block storage and the API is required before the installers, on the new node.
- drand and the beacon slot are removed together with the lottery (owner: "remove the lottery at the root").
- Open question to the owner: does a contract call that the network refuses still pay its small fee? (L9; proposal: yes)
- The rewritten `lending` contract needs a second reader. The self-naming note needs a second verifier by another author.

- [ ] Contracts `lending`, `clearing` and `vault` have too many paths for the z3 test (tests/prove skips them): prove their money rules in parts (each action by itself) or in Lean, before the installers.

## 23 Dec, 02:30
- Second verifier for the self-naming note: text ready (docs/SELFNAME-SPEC.md on selfname, 65 vectors); author must be the one of `verify-halves` or new, and must not read crates/bhram-selfname/src/{circuit,trace,proof}.rs or tools/spec_check.py.
- The app must tell receivers of self-naming notes to keep their proofs until the release that ends an emergency lock (claims of doubled notes are not stored).
- Open to the owner: emergency-lock rule for unclaimed offline money (one receiver is paid; with two nothing goes back to the payer); claim time 3 days; penalty of one note; fee of a refused call.

## 23 Dec, 07:00: two ideas of the owner, he said yes to both
- [ ] **Neighbour phones carry a payment.** A payer or payee without internet sends a sealed envelope by near radio (BLE, Wi-Fi Direct/Aware) to BHRAM phones around that are online; one of them takes it to the network and brings back the members' count, which it cannot forge. With a count the payment is final on the spot; without one it stays the bonded offline note as before. Own choice of the helper, small fee, bounds on battery, data and floods.
- [ ] **Random melody.** A fresh random sound pattern and an answer in the same pattern as an additional nearness check, above all where there is no UWB. A hint only: a missing or odd sound warns, never blocks. No fingerprint of a phone's speaker leaves the phone.
- Neighbour phones, state 07:35: text and core written (phones2 c398ff3, docs/NEIGHBOUR.md). Needed: the "instead" rule in the offline ledger module; from the node: page hash in blocks, a door for sealed envelopes, answers kept, pool root proof. Until the "instead" rule is in, the app gives no offline note once a slip is signed. Helper's fee: open to the owner.
- Before a release in the USA: patent US 7,729,204 (Microsoft, acoustic ranging) is listed as active until October 2027; somebody who knows patents must read its claims before the melody is in a public build.
- Wallet: number of keepers by amount (three of 100 with 33 crooks are all crooked about 1 in 30).

## Owner's decisions, 23 Dec 07:35 (popup)
1. Emergency lock, offline money not yet claimed: one receiver shown is paid; two shown, nothing goes back to the payer, the money waits for the release. Holds for offline, island and self-naming notes.
2. Time to claim an offline note: 3 days (was 24 h).
3. Penalty beside the bond: one note.
4. A refused contract call pays its small fee.
5. Neighbour phones help free of charge at the start; no helper's fee is built.
6. Light one-time keys for public payments (more speed): yes, after everything else is joined and tested.
7. Small change offline: talk only, he prefers notes split beforehand while online. Nothing is built from the list of 36 ideas before his clear yes.

- [ ] **Folder clash with another program (found 23 Dec).** The Windows app installed to `%LOCALAPPDATA%\BHRAM` and the node's default folder was `%LOCALAPPDATA%\bhram`; the owner's Super Lane lives in `%LOCALAPPDATA%\Bhram`, which Windows treats as the same folder. Repaired on appfix 8f24c4a (`BHRAM Chronofold`, `org.bhram.node`; refuses a stranger's folder; removes only its own files). Open: Windows build with `windows-smoke.ps1`. No BHRAM installer runs on the owner's PC before that is green.

- Owner, 23 Dec 08:35 (popup): no partial version tonight; everything complete first (26 to 28 Dec). PC keeps a quarter of its processor free.
- [ ] Invitation to a network should also carry the web addresses of a few nodes, so that a phone has nothing to type after joining (phones, 23 Dec); node and desktop authors, after the join.
