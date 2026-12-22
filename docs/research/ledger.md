# Proof-carrying cash: hypothesis test for BHRAM (22 Dec 2026)

[S] sourced, [D] derived, [O] opinion. Web sources were read through a summarising fetcher; recheck a number before publishing it. [L] = local code, not run.

## Verdict
- [O] The hypothesis is sound but **not new**. [Compact Shielded CSV][cscsv] (Sept 2026) already is it: post-quantum recursive notes, chain keeps only hashes.
- [D] A proof shows a note is *lawful*, never *unspent now*. Two offline copies carry equally valid proofs. Bonds and chips stay necessary.
- [O] Build "verify now, compress later": witnesses check every proof, later replace raw proofs with one. Do not copy the pure form, where only receivers check.

## What exists

| System | Ships today | Weakness |
|---|---|---|
| [Shielded CSV][scsv] | [S] 64 B/tx, ~100 tx/s on Bitcoin. [zkCoins][zkc]: test network, Plonky2; [another spec][hack] is a draft | [S] Lost wallet data: balance "irretrievable"; receivers hold all markers |
| [Compact Shielded CSV][cscsv] | [S] Paper and Lean proofs; 96 B for one input | [S] No implementation, proof system or timings given; markers cannot be pruned; no good proof of delivery |
| [RGB 0.12][rgb] | [S] Declared production-ready | [S] STARK history compression is only a goal |
| [Zero (LayerZero)][zero] | [S] Validators check proofs, not execution; mainnet was scheduled 30 Nov, launch not verified | [S] Hash-based prover is a prototype |
| [Tachyon][tach]/[Ragu][ragu] | [S] Proposal; code unaudited, Pasta curves | [S] [Hash-based replacement announced 2 Dec][tachpq] |
| [Mina][mina] | [S] Live recursive chain; 90 s slots since Sept | [S] [Upgrade broke app verification keys][minavk] |
| [Nockchain][nock] | [S] Live proof-of-work network | [S] Privacy and general proof verification not active |
| [Intmax2][intmax] | [S] Was live; claimed [4–6 B/tx][intpaper] | [S] **Paused Feb 2026; flaw in the balance-proof circuit; lost user data can lose funds** |
| Aztec | [S] Alpha, [1 TPS (March)][aztps]; [2.5 s laptop proof][azv5], self-reported | [S] [Post-quantum by 2030][azpq] |
| [ANNULAR][ann] | [S] Paper: one 426 KB proof per batch, 15 ms check | [S] 1,248 tx takes 99 s on a GPU |
| [Bonsai][bonsai] | [S] Prototype, ~525,000 payments/s, no validator markers | [S] Shows which account acted. [D] Pairing proof, not post-quantum |
| [FastPay][fast] | [S] Lab: 80,000 tx/s, <100 ms, no consensus | [D] Fees, stake and epochs still need agreement |
| [Sui][sui] | [S] Live; 0.40–0.65 s; owned objects may skip consensus | [S] Owned-object deadlocks |
| [Pod][pod] / [Linera][lin] / Radius | [S] Pod: testnet in October. Linera: **winding down before mainnet**. Radius: status not verified | [S] Linera ran out of funding |
| [Alpenglow][alp] | [S] Voting layer live 21 Oct; ~150 ms target | [S] 20% malicious + 20% offline |
| [Minimmit][mini] | [S] Paper; two rounds | [S] Needs n ≥ 5f+1, so [D] 7 witnesses tolerate 1, not 2 |
| Lean Ethereum | [S] [Devnets][lean]; [1,400 hash signatures aggregated in 1.15 s, 360 KB][leanvm] | [S] Not production ready; 8.6 GB RAM |

Supporting parts:
- **Marker pruning.** [S] [Bowe and Miers][obl] prune markers permanently via untrusted helpers. An [Ethereum prototype][hard] extends one proof per note each epoch, but absence look-ups leak metadata.
- **Lattice signatures.** [S] [32,768 ML-DSA-44 in 2.68 s, 49 B each][mldsa], on 16 cores. Usable Rust code: not verified.
- **Data availability.** [S] [Celestia's 3 Tb/s][cel] is a benchmark, not mainnet. [O] With ≤100 witnesses, replicate fully.
- **Light clients.** [S] [Guppy][guppy]: ~150 KB, trusts validators.

## 1. Novelty

**Done by others:** constant-size history proofs, hash-only chains, marker pruning, no re-execution, consensus-free payments, programmable private notes. [S] Collateral that repays a cheated merchant: [Snappy][snappy], 2020. [S] Offline smartcard cash, [32 hops, payee check <1 s][ibm].

**What BHRAM adds beyond Compact Shielded CSV and [Gutoski's comparison][gut]:**

| Part | Honest value |
|---|---|
| Bonded offline notes | [S] That paper mentions no offline payments, bonds or hardware keys. **The real addition** |
| Chip keys setting limits | [O] Known alone; joining them to bond and freshness is unusual |
| Own witness mesh | [D] Instant finality versus their open choice of consensus; engineering, not novelty |
| BHRAM Script | [D] Adds a feature they list as future work; Aztec, RGB and Zero have programmability |
| Seed recovery and public supply check | [O] Safer, but heavier than their 96 B |

They have formal proofs; BHRAM does not. **Uncombined, as far as I found:** post-quantum lineage proof + pruned markers + seed recovery + bonded chip-tiered offline spending + public supply, in one running network. Absence from my search is not proof.

**Unsolved:** offline double-spend prevention without trusted hardware; proof of delivery; private absence look-ups; private multi-hop offline transfer that still names the cheat.

[O] Permitted claim, once running: "To our knowledge, the first test network combining post-quantum proof-carrying notes with bonded offline cash." "After blockchain" is a slogan: blocks and BFT remain.

## 2. Architecture

**Online payment**
1. Payee sends a request; payer proves ownership, membership, equal value and fresh markers.
2. Witnesses check the proof, reject used markers, vote. Final in 1–2 s (V2 target).
3. A compactor folds the epoch's proofs into one. Witnesses verify it, then drop raw proofs after a retention window.
4. Epoch closes: the marker set becomes a root. Wallets extend each note's "not spent in that epoch" proof.

| Party | Keeps |
|---|---|
| Witness | Current markers, sealed roots, commitment frontier, public stake/supply, latest proofs |
| Archive (anyone) | Encrypted notes, markers, epoch proofs |
| Wallet | Seed, notes, paths, one proof per note |
| Phone offline | The same, plus validator-set root ≤24 h old |

**Sizes**
- Raw private proof ~136 KB [L].
- [D] After compression: ~160 B plus ~2.3 KB encrypted notes for two outputs. That 2.3 KB buys recovery from the seed; keep it.
- [D] 10 payments/s × 2 markers × 32 B = 55 MB/day unpruned.
- [D] A 67-vote certificate with Ed25519 + ML-DSA-65 is ~226 KB: 19.5 GB/day at one block/s. **Compress this before anything else.**

**Bottleneck**
- [D] Now 15 private payments per block (300 work units ÷ 20 [L]): 7–15/s.
- [D] Compression, extrapolated from Plonky3's 8-to-1 layer (641 ms), handles ~11 proofs/s on an M4 Pro at best. It lowers storage, not compute.

**Trust.** Under one third bad weight for uniqueness and finality. Validity rests on the proof system.

**Post-quantum.** Hash proofs and ML-KEM/ML-DSA: yes. Tor: not assessed. [S] [Proximity gaps fail near capacity][prox]; [O] use proven-regime parameters. [D] Current pool settings give ~104 bits in the Johnson-bound estimate; needs an expert.

**Public and private together.** Stake, bonds, emission, faucet and fees stay public. Money crosses a turnstile: pool withdrawals never exceed deposits. Each private payment reveals only its fee, split 50/10/40. Rewards are public notes that owners may shield.

**Offline benefit**
- [D] For one hop, a synced receiver needs only a Merkle path (~1 KB) and signatures, not recursion. Recursion helps pruning, privacy and multiple hops.
- [S] Classic transferable e-cash [must grow per hop][cp]. [O] Allow **one offline hop** at genesis.
- [D] A ~150 KB proof takes roughly 3 s over NFC, extrapolating from [PayOff][payoff]; use Wi-Fi/Bluetooth.
- Bonded notes stay public, as in OFFLINE.md.

## 3. Feasibility in Rust

| Device | Evidence |
|---|---|
| Phone | [S] [Most phones 3–10 s, ≥3 GB RAM][fib], different circuit. **BHRAM recursion on phones: unmeasured** |
| Laptop | [S] [Plonky3 recursion][p3]: 100 ms per later layer, M4 Pro. [S] [Plonky2 lineage step][pcc]: 1.03 s, constant 158 KB, 3.8 ms check |
| Server | [S] Aggregate checks 4–15 ms in the systems above |

Plonky3 recursion is [unaudited and not for production][p3doc]; its zero-knowledge mode has no published timing. BHRAM already uses Plonky3 0.8 and [Malachite][mal] [L], itself alpha and unaudited. [S] Malachite reports 780 ms finality with 100 validators; [D] BHRAM's larger signatures will be slower. [O] Direct proofs are feasible now; recursion is research.

## 4. Three hardest risks

1. **A proof bug prints money.** [S] [Orchard's flaw][orch] lay hidden four years; exploitation cannot be ruled out. *Fallback:* turnstile, pool cap, retained raw proofs, independent second verifier, versioned pool with public exit. This limits loss; false notes stay unidentified.
2. **Wallet proof lost or stale.** [S] Shielded CSV and Intmax2 show it. *Fallback:* encrypted notes on archives, seed rescan, rebuildable proofs, several helpers. If absence proofs fail, keep all markers (~20 GB/year at 10/s).
3. **Recursion too slow, big or weak on phones.** *Fallback:* keep today's direct 136 KB proof; let servers do only public compression. Never send spending keys to a helper.

## 5. Build plan

The existing ledger and module interface stay.

0. **Decide and measure:** one recursive step on a real phone, laptop and server. Go if phone ≤10 s, ≤2 GB, proof ≤200 KB [O].
1. **Direct proofs:** private-pool module, turnstile, seed recovery, all markers kept.
2. **Offline module:** one hop, bond, chip tiers, settlement.
3. **Certificate compression,** then epoch proof compression; run beside raw proofs first.
4. **Wallet lineage and absence proofs,** then marker pruning.
5. **Optional:** consensus-free fast path for simple notes; multi-hop offline.

**Decide before genesis**
- Versioned proof and pool ids; upgrade and exit rules without an admin key.
- Marker formula including epoch; note format reserving a lineage-proof field.
- Hash and field; security target; proven-regime parameters.
- Commitment tree depth and epoch length; [L] depth is 28, ~268 million notes per tree.
- On-chain encrypted notes: yes (recommended).
- Retention window for raw proofs; who pays archives and compactors.
- Pool cap.
- Does "two signatures on everything" cover private spends? [D] Hybrid signatures and keys add ~5.4 KB and could link payments; use proof-based authorisation. **Owner must decide.**
- 3f+1 consensus, not 5f+1 (recommended: 5 of 7 stays).
- One offline hop; bond and flag rules.

[cscsv]: https://arxiv.org/pdf/2609.32015
[gut]: https://ggutoski.github.io/shielded-csv-tachyon/
[scsv]: https://eprint.iacr.org/2025/068.pdf
[hack]: https://hackmd.io/H7BO61ART0CazAh752K2eQ
[zkc]: https://zkcoins-com.pages.dev/
[rgb]: https://delvingbitcoin.org/t/rgb-consensus-production-release-v0-12/1822
[zero]: https://crypto.news/layerzero-post-quantum-prover-zero-mainnet-launch/
[tach]: https://pro.edgex.exchange/en-US/news/article/zcash-integrates-tachyon-into-zakura-common
[ragu]: https://github.com/tachyon-zcash/ragu
[tachpq]: https://cryptobriefing.com/zcash-shielded-pool-quantum-safety-tachyon/
[mina]: https://docs.minaprotocol.com/network-upgrades/mesa
[minavk]: https://cryptoslate.com/zero-knowledge-apps-go-dark-after-chain-upgrade-breaks-their-underlying-verification-keys/
[nock]: https://github.com/nockchain/nockchain
[intmax]: https://ethbeat.org/layer2s/projects/intmax
[intpaper]: https://eprint.iacr.org/2023/1082.pdf
[aztps]: https://aztec.network/blog/alpha-network-security-what-to-expect
[azv5]: https://thedefiant.io/news/blockchains/aztec-launches-alpha-v5-on-mainnet-with-faster-private-proving
[azpq]: https://www.cryptotimes.io/2026/10/16/aztec-sets-2030-target-for-full-post-quantum-blockchain-migration/
[ann]: https://eprint.iacr.org/2026/2596
[bonsai]: https://eprint.iacr.org/2026/1987.pdf
[fast]: https://arxiv.org/abs/2003.11506
[sui]: https://www.sui.io/blog/mysticeti-v2-sui-consensus
[pod]: https://www.rootdata.com/projects/detail/pod?k=MTQzMzg%3D
[lin]: https://crypto.news/linera-winds-down-despite-12m-in-prior-funding/
[alp]: https://solana.com/upgrades/alpenglow
[mini]: https://arxiv.org/abs/2508.10862v7
[lean]: https://blog.lambdaclass.com/ethlambda-devnet-5-and-beyond/
[leanvm]: https://github.com/leanEthereum/leanMultisig
[obl]: https://eprint.iacr.org/2025/2031
[hard]: https://ethsystems.org/writeups/exploring-hardened-shielded-pools/
[mldsa]: https://eprint.iacr.org/2026/2936
[cel]: https://en.cryptonomist.ch/2026/10/01/celestia-fibre-throughput/
[guppy]: https://arxiv.org/pdf/2609.07963
[snappy]: https://arxiv.org/abs/2001.01278
[ibm]: https://eprint.iacr.org/2024/1746.pdf
[prox]: https://arxiv.org/pdf/2604.09724
[cp]: https://www.di.ens.fr/~fuchsbau/ATEC.pdf
[payoff]: https://arxiv.org/html/2408.06956v1
[fib]: https://arxiv.org/pdf/2510.14693
[p3]: https://plonky3.github.io/Plonky3-recursion/appendix/benchmark.html
[p3doc]: https://plonky3.github.io/Plonky3-recursion/print.html
[pcc]: https://eprint.iacr.org/2026/2992
[mal]: https://docs.rs/crate/arc-malachitebft-app/latest/source/README.md
[orch]: https://blog.blockstream.com/what-the-zcash-orchard-bug-reveals-about-verifiable-supply/
