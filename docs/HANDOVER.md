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
| Chain (core, ledger, consensus, zones) | core, ledger | affc70449b9ce1e9e |
| Node, network, API | nodes | a31f54a2cfb4730d6 |
| Wallet, CLI | money | a09aae71d2539d4f0 |
| Desktop, installers, workflows | desktop | a3b738a03864a1d3e |
| Private pool, compression | private, fold | ab405dc00f4fb2696 |
| Offline, self-naming, island | offline, selfname, island | ac14c831e7c2039f4 |
| Language | lang | a472fe06694c37d19 |
| Design, public site | design | ae634d6bdff417646 |
| Web wallet, phone apps | web | ad9d0f1154c5402f4 |
| Tor, Nym | privnet | a023fa3699e51f317 |
| Online invention | beyond | a764d5b707571ec89 |
| Offline invention | beyond-offline | abb4276e57e582cb4 |
| Root cause of the vote problem | root-cause | `a602326cffebb8a87` |
| Second proof verifier (never shows it private/fold code) | verify2 | `ade5a9ec54970d678` |
| Desktop interface design | gui | `a2c5e32b47c3acae3` |
