# Everything that was decided, and its proof

Owner's order, 22 Dec 2026: every item is built to its best form, none is postponed, forgotten or left half connected. An item is done only when the proof column names a passing test or measurement on `main` and a second person (not its author) has checked it. The release is blocked while any row is open. Status: open, building, built (author's tests), checked (independent), blocked (with the reason).

| # | Item | Where | Status | Proof |
|---|---|---|---|---|
| 1 | Supply cap, 3.69% emission, 50/10/40 fees, 80/20 pool, n/7 below seven | ledger | built | |
| 2 | BFT finality 1 to 2 s, up to 100 validators, blocks as record | consensus | building | |
| 3 | 7 processes: 2 killed continue, 3 killed stop safely and resume | node | built | `bhram devnet --check` PASSED, repeated by the coordinator 22 Dec 03:35 (branch nodes, before the key change; repeat after it) |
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
| 16 | Second independent proof verifier | verify2 | building | from the specification at private 9a37cc5 only |
| 17 | Proof compression per epoch | fold | building | |
| 18 | Versioned slot for lattice folding | fold | building | |
| 19 | Offline cash: the owner's ten points | offline | building | |
| 20 | Chip tier with real attestation | offline, phone | building | |
| 21 | 30 min without chip, 6 h half-life with chip, one hop | offline | building | |
| 22 | Light-speed distance check | offline, phone | building | |
| 23 | Self-naming note | selfname | building | BLOCKERS from the design check: (a) a claim is not signed by the payee, anyone can take it; (b) the refund commitment is never proven to equal the note's value; (c) after a flag, forged claims can dilute the harmed payout |
| 24 | Island note | island | building | |
| 25 | BHRAM Script language, people's programs on from day one | lang | building | |
| 26 | Dormant safe, cycle clearing | lang | open | |
| 27 | Peer network: node to node, no central server | net | building | |
| 28 | Adaptive (fungal) links with eclipse protection | net | open | |
| 29 | Stem routing | net | open | |
| 30 | Tor and Nym routes in the apps | privnet | open | |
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

## Ideas to consider, not decided
- Owner, 04:52: an AI model split over the members' computers. View: never let a language model decide about money (it can be talked into mistakes and differs between machines); possible later uses: paid useful work for members' idle computers, priced in BHRAM; a watching model on each node that can only warn.
- Owner, 05:04: an AI that grows with the network until it is the largest anywhere. View: one model split over homes is too slow (every word crosses the internet many times); a swarm of many small complete experts, with a router that asks only the few that fit, does grow with members. Known neighbours: Petals, Fortytwo, Gradient (VeriLLM, arXiv 2509.24257: about 1% checking cost claimed, needs one honest checker). What BHRAM could add: private, instant micro-payments, budgets the network enforces (built), bonds for false work. Side idea, decided later.
