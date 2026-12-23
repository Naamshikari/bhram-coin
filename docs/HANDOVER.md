# Handover, 22 Dec 2026, 04:20

All earlier workers were stopped by accident and cannot be resumed. Every branch holds their work; the last commit "WIP saved when the workers were stopped" is untested. You continue one part. You did not write it: read the part's own document and tests before you change anything, and trust tests over comments.

Read in this order: docs/V2.md (rules, layout, decisions), docs/CHECKLIST.md (every item, its status, blockers, order of work, north star), docs/CHRONOFOLD.md, docs/OFFLINE.md, docs/DESIGN.md, docs/reviews/DESIGN-CHECK-1.md, docs/research/*.md. Part documents live on the branches: KEYS.md (core), CONSENSUS.md and LEDGER.md (ledger), PRIVATE-POOL.md and PRIVATE-SPEC.md (private), SELFNAME.md (selfname), BHRAM-SCRIPT.md (lang).

## Goal
Today: the owner installs BHRAM on his Windows PC and pays between two wallets, public and private, over a real network of nodes. Then everything else in the checklist. Nothing is dropped, nothing is shown as working before it is.

## Rules of work
- Worktree /home/claude/v2wt/<branch>, own branch only, commit small and often (a stop can come at any time), merge main and the branches you build on, never push, never touch the owner's computers, contact nobody outside. The coordinator merges, pushes and talks to the owner.
- Machine: 2 CPUs, 7 GB, about 14 workers. RUSTUP_TOOLCHAIN=stable, cargo -j 1, CARGO_INCREMENTAL=0, target dir /home/claude/tgt2/<branch>, own scratch subfolder. Write and think first, compile rarely, no long sweeps here: those go to .github/workflows/heavy-tests.yml, started by the coordinator. Do not work around blocked hosts.
- Never stop other workers' processes. Clean up your own.
- Talk to other workers by agent id with SendMessage for interface points only; ids are at the end of this file.
- Final report 400 words or fewer: what works with the test that proves it, what does not, what you did not verify.

## Workers
| Part | Branches | id |
|---|---|---|
| Chain (core, ledger, consensus, zones) | core, ledger | abc2a6306b945c6e2 |
| Node, network, API | nodes | a084d3385f34d8743 |
| Wallet, CLI | money | a04b841975d451ccc |
| Desktop, installers, workflows | desktop | a865b130acafd55f9 |
| Private pool, compression | private, fold | a47a9161fcac7246c |
| Offline, self-naming, island | offline, selfname, island | ae5afdbe27efe4f09 |
| Language | lang | aa0bb4d08632495d8 |
| Design, public site | design | aa9c8311ffc567516 |
| Web wallet, phone apps | web | a06e539565295ec0a |
| Tor, Nym | privnet | a94fcc7da73741a14 |
| Online invention | beyond | afdf9eb36c292623c |
| Offline invention | beyond-offline | aa57a2f7acf7cb976 |
| Root cause of the vote problem | root-cause | `a230d8181bb5aa89e` |
| Second proof verifier (never shows it private/fold code) | verify2 | `ac1f97286a9469222` |
| Desktop interface design | gui | `ac70b9ab72a1da8cf` |

## Standing permission (owner, 22 Dec, 06:05)
His phone keeps pressing Stop by accident when he sends a message, and that kills every worker. He answered: always start them again by yourself, without asking. If he really wants to stop he will write it.
At a restart: save WIP in all worktrees, run hand/digest.py in the scratchpad, start each worker again with COMMON.md and its notes.

Standing order of the owner, 22 Dec 06:06: if all workers are stopped by an accidental Stop press, start them again without asking. If he really wants a stop he writes it in a message. Handover notes: scratchpad hand/digest.py.

22 Dec 10:05: a usage limit stopped everything at 06:58. Since then only six workers run (chain, node, wallet, desktop, interface, coin and site), goal: one BHRAM put together on the owner's PC. The other ids in the table are dead; their work is committed (notes: scratchpad hand/*4-2.md). Restart them after the merge, not all at once.
