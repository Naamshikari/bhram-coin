# Ideas from nature, physics and theory for Chronofold (22 Dec 2026)

[S] sourced, [D] derived here, [O] opinion. Pages read through a summarising fetcher; nothing built or measured.

## Verdict
- [O] Nature supplies good questions, not security. Every survivor is known computer science; the possible inventions are two combinations.
- [O] Offline copying stays possible without quantum hardware, unbroken chips or an honest local group.
- [D] **Warning about today's design.** A copied note pays off once accepted copies exceed bond + 1. At 10 taps an hour, a no-chip note (25, bond 5×) gains 250 and loses 150 in one hour. The half-life does not stop this: the first hour has the full limit.

## Ten best
Impact / buildable now / novelty, total of 30 [O].

| # | Idea and source | Mechanism and gain | Prior art | Attack it opens | Score |
|---|---|---|---|---|---|
| 1 | **Self-naming note** (algebra, not biology) | Paying twice reveals the payer's secret; paying once does not. Offline privacy goes from none to "one of all armed notes" | [CFN-style STARK demo][euro], [RLN][rln], [DAPS][daps] | Interrupted tap could slash an honest payer | 9/6/6 = **21** |
| 2 | **Island note** (bacterial quorum sensing) | 5 of 7 local keepers sign once per note: zero double acceptance while ≤2 are bad, no internet | [FastPay][fast], [Fedimint][fedi], [Crunchfish reserve-pay-settle][crunch] | Jamming; captured keepers | 9/7/5 = **21** |
| 3 | **Epidemic limit** (outbreak threshold) | Set limits so copies accepted before the flag arrives < bond + 1 | Epidemic theory; not found for this use | Attacker lies dormant, then strikes | 7/9/5 = **21** |
| 4 | **Dormant safe** (spores) | Savings leave only after a delay; owner cancels to a preset address | [Bitcoin vaults][vault] | Cancel-spam; owner asleep | 8/9/2 = **19** |
| 5 | **Cycle clearing** (metabolic loops) | A owes B owes C owes A: cancel without money. [S] [25% less net debt; 50% with mutual credit][sardex], but [~10% on Italian invoices][cycles] | Cycles, Sardex, Slovenia | Fake invoices; reveals trade links | 8/7/3 = **18** |
| 6 | **Two-strand check** (DNA proofreading) | Two independent proof verifiers must both accept | [Fedimint, three codebases][fedi] | One bug halts the pool | 8/8/2 = **18** |
| 7 | **Fragment archive** (DNA storage codes) | Any 34 of 100 pieces rebuild raw proofs. [D] 117 → 3.5 GB/day per witness at 10 payments/s | [Walrus: 3× to 4.5×][walrus] | Withheld fragments | 7/8/2 = **17** |
| 8 | **Send only surprises** (predictive coding) | Peers exchange differences, not lists. [S] [4.4× less traffic][riblt] in an Ethereum sync test | Rateless IBLT | Crafted differences burn CPU | 6/9/2 = **17** |
| 9 | **Stop signal** (honeybees) | Frees notes stuck by conflicting fast-path spends; speeds nothing alone | [FastUnlock][unlock] | Unsafe unless certificates are visible | 6/5/3 = **14** |
| 10 | **No-cloning cash** (quantum) | Would *prevent* offline copies with no trusted chip or neighbours | [One-shot signatures][oss]; [S-tokens][stoken] | Needs quantum storage; relies on obfuscation | 10/1/2 = **13** |

Notes
- [S] Bees do break ties with [stop signals][bees]; the gain here comes from the lock rule.
- [S] Coding-agent versions of one program still [failed together more than chance][nver]; three-way voting cut failures about 3×.
- [S] S-tokens gained 12–40 microseconds between fixed sites. [O] Not phone technology.

## Rejected openly [O unless marked]
| Idea | Why |
|---|---|
| Holographic principle | A state root already summarises state |
| Time crystals, fireflies | No payment property improves |
| Landauer limit, entropy | Real, but no design choice follows |
| Metastability | BFT is firmer with ≤100 witnesses |
| Self-organised criticality | A warning, not a feature: [S] [payments can jam in cascades][cascade] |
| Ant foraging | Known congestion control |
| Proving a phone's location | [S] [Impossible classically against colluders][pos] |
| Physical unclonable functions | [PUF-Cash][puf] exists; no phone interface found |
| Witness encryption, obfuscation | [Active research][wie]; too immature |
| Delay functions | The draw already mixes an outside beacon |

## Build now
**The owner decides** each.

1. **Epidemic limit.** [D] Require λT < m+1: λ = successful copies per hour, T = hours until the next victim holds the flag, m = bond multiple. At λ = 10, T must be under 24 minutes (bond 3×) or 36 minutes (5×). Simulate both. If real T is longer, cut the first-hour limit or raise the bond. Assumes the thief resells at full value.
2. **Dormant safe.** One BHRAM Script template: 24-hour wait, cancel key, fixed recovery address. It also softens a stolen backup key. Law 3 holds: nothing is final during the wait. [S] Personal wallets lost [$713M in 2025][theft].
3. **Two-strand check.** A second verifier written from the specification, never from the first code. Disagreement stops only the private pool. It targets the worst risk in `ledger.md`: a proof bug that prints money. A shared specification error survives.

## Research invention A: the self-naming bonded note
**Claim to test:** hash-based private offline cash whose second spend exposes a bonded cheat, with no issuer.

**Setup.** Wallet secret `s`; public bond account stores `B = H("bond", s)`.

**Arming, online.** Pick 256 random `x[i,0]`; set `x[i,1] = x[i,0] + s` in the field. `R` commits to all 512 hashes `H(i,b,x[i,b])`. The note commitment contains `R`, a fixed denomination `v` and expiry, so one note has one `R`. A zero-knowledge STARK proves:
- the note exists, and serial `N` and `R` belong to it;
- every pair differs by the `s` inside a bond at least 7 days old;
- slot tag `H(s, epoch, j)` uses `j < J`, so one bond cannot back unlimited notes.

Public: `N, R, v`, expiry, slot tag, roots. Ready before the tap.

**Tap.** Payee sends `c = SHA3-256(payee key, N, R, v, fresh nonce, time)`. Payer reveals `x[i,c_i]` and the other 256 hashes. Payee checks proof, hashes, expiry and flags.

**Double spend.** Different `c` values differ in at least one bit, so subtraction gives `s`, hence `B`. The bond is cut and the wallet flagged.

**Costs.** [D] Opening ≈ 16 KB; ≈ 1,100 hashes in the circuit. Proof size is assumed near today's 136 KB.

**Security games**
1. Win by producing two accepted openings of one `N` without revealing `s`.
2. Win by slashing a payer who opened once.
3. Win by linking an opening to its bond, better than chance among armed notes.

**Known weak points**
- Prevents nothing: break-even stays at 4 or 6 copies.
- After an interrupted tap, only the *same* `c` may be resent; otherwise recover online. Never restore armed notes from backup.
- Once `s` is public, others can forge second openings of the cheat's other notes. Cap payouts by the bond and cut off late claims.
- Few users means little privacy.

**Prior art.** [S] An [independent 2026 demo][euro] already reveals double-spenders using a STARK: 52 KB, 32 ms to prove; no bond mentioned, and the issuing bank can link payments. See also [BitVM][bitvm] (hash-pair penalties), [Ruffing et al.][liar] (coins lost for equivocation), RLN and [lattice e-cash][lattice]. [O] Possibly new: precomputed proof + anonymous bond + issuer-free slashing. Finding no match is not proof.

**Experiment.** Compare with the demo's simpler proof-after-challenge method. Kill it on any of:
- one honest slash in a million simulated taps, with crashes at every step;
- arming over 10 s, or tap over 1 s at the 95th percentile, on a mid-range phone;
- a linking advantage above 5%;
- a specialist wins game 1 or 2;
- the simpler method being as fast (then use that).

## Research invention B: the quorum-switching island note
**Claim to test:** one note that is copy-*proof* where enough neighbours are reachable, and copy-*punished* where they are not.

**Setup.** An island registers `n = 3f+1` bonded keepers on chain (first: 7, f = 2) and a cap `E` on locked value. A note from A is locked to it, with spend deadline `t1` and claim deadline `t2`.

**Pay.** Keepers see only `(N, c)`. Each durably records and signs the first `c` for `N` before `t1`, never another. Five signatures give `Island-final`; anyone may submit the certificate. [D] Five Ed25519 + ML-DSA-65 signatures ≈ 17 KB.

**Fallback.** Without five replies, the payee may accept `Bonded` under A. A certificate beats a bonded claim; the loser is paid from the bond, within its limit.

**Return.** Unclaimed value goes back only after `t2`.

**Safety argument.** [D] Two groups of 5 of 7 share at least 3 keepers. With ≤2 bad, an honest keeper would have signed twice: contradiction. This needs no chip or clock. Refunds *do* need a certificate online before `t2`; [S] [certificate systems cannot safely unlock on hidden certificates][unlock].

**Limits**
- With 3 bad keepers, one note can be sold many times. The ledger loses at most `E`; shops can lose more than slashing covers.
- Three silent keepers or a jammer stop it.
- Notes must be armed for that place. Keepers learn local activity.

**Prior art.** [S] FastPay (quorum), Fedimint (federated e-cash), Crunchfish's reserve-pay-settle patents (US, Europe), [Mastercard's][mc] offline multi-hop patent, [DSM][dsm] (claims offline finality). **A patent lawyer should check before release.** [O] Possibly new: the switch between prevention and punishment, not the quorum.

**Experiment.** Model-check fallback and refunds first. Then seven phones, no internet, 1,000 payments, with crashes, clock errors, two malicious keepers, splits and jamming. Kill it if one double `Island-final` appears with ≤2 bad, a valid certificate loses to a refund, or under 95% finish in 2 s.

## One-page architecture
```
ONLINE   wallet -> STARK -> two verifiers -> witnesses (5 of 7) -> final
                                  |-> proofs folded; raw copies in 34-of-100 fragments
SAVINGS  dormant safe: 24 h wait, cancel to recovery address
ARM      online: lock note, fix R, prove bond, choose island
OFFLINE  light-speed distance + freshness + flags
           5 of 7 keepers reachable?  yes -> Island-final (copy blocked)
                                      no  -> Bonded (copy names itself)
RETURN   certificate > bonded claim > refund after t2
CONTROL  measured copy rate, flag delay -> next limits (automatic cuts only)
```
All existing parts stay. A changes two written rules: offline notes stop being linkable, and proof of copying becomes two openings, not two signatures.

Hedge: [S] [November's lattice papers][csa] do not break ML-DSA or ML-KEM in practice. [O] Keep algorithms replaceable.

## Honest comparison
BHRAM entries are **design targets**, not results.

| System | Final | Private | Offline | Quantum-safe today | Where BHRAM is worse |
|---|---|---|---|---|---|
| **BHRAM** | 1–2 s target | Pool; offline not yet | Bonded, one hop | Designed so | Unaudited, no users, no value |
| Bitcoin | [S] [~60 min][final] | No | No | No | Security record, decentralisation |
| Ethereum | [S] [~13 min][final] | Not by default | No | No | Apps, validator count |
| Solana | [S] [~150 ms target][alp]; voting upgrade live | No | No | No | Speed, throughput |
| Zcash | [S] [25 s block target][zec] | Optional, strong | No | Not fully | Years of review, privacy crowd |
| Monero | ~20 min to respend | [S] Default, [ring of 16][xmr] | No | No | Privacy for everyone |
| Cash | Instant | Strong | Unlimited hops | Not applicable | Simplicity, no battery |
| Cards | [S] [1–3 s approval; reversible up to 120 days][final] | No | Limited | Not assessed | Acceptance, refunds, credit |
| Instant bank | [S] [Seconds][final] | No | Usually no | Not assessed | Legal recourse, stable value |

**Where banks fail people:** [S] sending money abroad costs [6.36% on average][remit]; UK push-payment scams took [£576M in 2025][ukf]. But banks repaid 61%. BHRAM would repay none.

**Coming rival:** [S] the [digital euro][deuro], politically agreed on 10 December, with offline taps; pilot in late 2027.

## Not verified
Read these before any novelty claim; I could not open them: [Unicity][uni] (close off-chain rival), [Briolette's "partition mode"][brio], [DECaMeL][decamel]. Patent search was shallow. Bees, cascades, position, PUF, witness encryption, FastPay, RLN, Ruffing and lattice e-cash links were seen only as search listings. Unlinked table entries are general knowledge.

[euro]: https://github.com/atoranzo/euro-digital-zk
[rln]: https://rate-limiting-nullifier.github.io/rln-docs/what_is_rln.html
[daps]: https://eprint.iacr.org/2018/790
[fast]: https://arxiv.org/abs/2003.11506
[fedi]: https://www.tftc.io/fedimint-three-implementations-federated-cashu-berlin-2026
[crunch]: https://news.cision.com/crunchfish/r/crunchfish-receives-decision-to-grant-for-its-initial-fundamental-offline-payment-innovation-in-euro,c4154952
[vault]: https://www.spark.money/research/bitcoin-script-vaults-explained
[sardex]: https://econpapers.repec.org/RePEc:gam:jjrfmx:v:13:y:2020:i:12:p:295-:d:452515
[cycles]: https://arxiv.org/html/2507.22309v1
[walrus]: https://arxiv.org/html/2505.05370v2
[riblt]: https://arxiv.org/abs/2402.02668
[unlock]: https://arxiv.org/pdf/2610.41207
[oss]: https://eprint.iacr.org/2025/486
[stoken]: https://arxiv.org/html/2408.13063v2
[bees]: https://news.cornell.edu/node/271186
[nver]: https://arxiv.org/html/2606.20158
[cascade]: https://www.newyorkfed.org/research/staff_reports/sr259.html
[pos]: https://arxiv.org/pdf/1009.2490
[puf]: https://mdpi.com/2410-387X/3/3/18/htm
[wie]: https://arxiv.org/pdf/2611.28552
[theft]: https://www.theblock.co/post/382477/crypto-hack-2025-chainalysis
[bitvm]: https://bitvm.org/bitvm.pdf
[liar]: https://www.cs.purdue.edu/homes/akate/publications/Non-equivocationWithBitcoinPenalties.pdf
[lattice]: https://eprint.iacr.org/2020/614.pdf
[mc]: https://patentsgazette.uspto.gov/week41/OG/html/1539-2/US12443946-20251014.html
[dsm]: https://www.deterministicstatemachine.org/
[csa]: https://cloudsecurityalliance.org/blog/2026/12/17/my-analysis-of-anthropic-s-recent-paper-on-lattice-based-encryption-and-more
[final]: https://www.spark.money/research/payment-finality-comparison-blockchains
[alp]: https://solana.com/upgrades/alpenglow
[zec]: https://www.kucoin.com/news/flash/zcash-s-nu7-upgrade-activated-private-payments-confirm-3x-faster
[xmr]: https://infomonero.com/explainers/monero-fcmp-plus-plus/
[remit]: https://remittanceprices.worldbank.org
[ukf]: https://www.ukfinance.org.uk/news-and-insight/press-release/fraud-report-2026-press-release
[deuro]: https://finwire.io/news/crypto-news/eu-reaches-digital-euro-agreement-to-enable-offline-payments-and-protect-cash
[uni]: https://arxiv.org/html/2606.02181
[brio]: https://github.com/Briolette/briolette/issues/68
[decamel]: https://eprint.iacr.org/2026/3329
