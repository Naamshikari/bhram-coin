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
| Chain (core, ledger, consensus, zones) | core, ledger | ae083375ee7f7d941 |
| Node, network, API | nodes | ae7c36d7ad1464300 |
| Wallet, CLI | money | a2f53c33df1f8c551 |
| Desktop, installers, workflows | desktop | ab88106711329b5d8 |
| Private pool, compression | private, fold | a08e2fd911a9b232b |
| Offline, self-naming, island | offline, selfname, island | a196d1b8e897cd9b5 |
| Language | lang | a484566c0fb7e8461 |
| Design, public site | design | acf31021253376099 |
| Web wallet, phone apps | web | a50c7511bb02047c6 |
| Tor, Nym | privnet | a1ed4274c8c6a3572 |
| Online invention | beyond | a1c1f2f315b5cd88c |
| Offline invention | beyond-offline | a9f03bf6414f6b7ff |
| Root cause of the vote problem | root-cause | `ad3d283ae75194366` |
| Second proof verifier (never shows it private/fold code) | verify2 | `a122f57c0d86a02bc` |
| Desktop interface design | gui | `ab4371caf5b199185` |

## Standing permission (owner, 22 Dec, 06:05)
His phone keeps pressing Stop by accident when he sends a message, and that kills every worker. He answered: always start them again by yourself, without asking. If he really wants to stop he will write it.
At a restart: save WIP in all worktrees, run hand/digest.py in the scratchpad, start each worker again with COMMON.md and its notes.
