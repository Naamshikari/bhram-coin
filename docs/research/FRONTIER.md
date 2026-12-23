# Frontier sweep: what the world has, where BHRAM stands, what to take (22 Dec 2026)

Order of the owner, 22 Dec 19:10: look at every technology, research and security of today and of the future, take what is best from all coins, find what is weak, improve it or invent. This page is the answer of one researcher in one evening, with 75 web calls. It does not repeat docs/research/ledger.md, nature.md, language.md, rivals.md, BETTER.md, CHRONOFOLD-VOTE.md or FOLD-CHOICE.md; it builds on them.

Labels. **[S]** read in the source named (through a summarising fetcher, so wording is second hand). **[H]** only the headline of a search result was seen, not the page. **[K]** known before this sweep, not fetched again today. **[D]** derived here. **[O]** opinion. "Better", "equal", "worse" compare designs on paper unless said; **BHRAM has no users, no value, no outside review, and almost all of it is unmeasured on the real internet.** Nothing on this page claims "first" or "best": a short search that finds nothing proves nothing.

## 0. What the year 2026 taught, in eight lines

1. **AI finds attacks faster than people fix them.** Anthropic's SCONE-bench: models wrote exploits for 207 of 405 real contracts; exploit value on 2025 problems doubled about every 1.3 months [S][scone]. OpenAI's EVMbench: exploit success 71% for GPT-5.3-Codex, up from 33% [S][evmb]. Project Glasswing: over 10,000 high or critical flaws found by Claude Mythos in partners' software, about 3,900 projected confirmed in open source, **75 of 530 disclosed ones patched** by 22 May; a forged-certificate exploit in wolfSSL [S][glass].
2. **AI broke a post-quantum signature.** Claude reduced HAWK key recovery to SVP in dimension n/2+1 (HAWK-512 from about 2^150 to 2^108); the authors withdrew HAWK from NIST on 29 July 2026 [S][hawk][nist3]. Follow-ups named Poseidon and SHA-1 among further targets [S][tnw]. Lattice signatures can lose half their margin in a summer.
3. **Counterfeit bugs are real and found late.** Zcash Orchard: a circuit flaw that could make ZEC from nothing, found May 2026, emergency soft fork 2 June, ZEC fell more than 50%; the turnstile is what let people check the 21 M cap afterwards [S][orch]. Liquid: a cache key in range-proof checking left out the asset and script context, a proven proof was reused, about 4,000 unbacked L-BTC minted and pegged out, 95% of the reserve; **the fix was merged but not in a tagged release** [S][liq].
4. **Keys die by silent weakness.** Coldcard Mk2/Mk3 firmware from 2021 skipped the hardware random source and fell back to a PRNG seeded by device id and timer, about 40 bits; about 7,300 addresses drained from 30 July 2026 [S][cold].
5. **Most money is lost through signing systems and people, not cryptography.** Binance, 29 Oct 2026: about $6.3 B from hot wallets through compromised signing systems and an EIP-7702 delegation, keys not leaked [S][bin]. Drift, April: two of five council signers gave pre-signed, non-expiring approvals (durable nonces) a week before use; $285 M [S][drift]. 2026 total about $10 B, 86% attributed to North Korea [S][fork]. Ledger units from one reseller had an implant that copied recovery words [S][bm].
6. **Violence and fraud are the ordinary person's risk.** Wrench attacks: over $30 M stolen in H1 2026, kidnappings 52% of cases, home invasions 37%, family members targeted in 25-30% [S][wrench]. Scams: $17 B in 2025, impersonation up 1,400%, AI-linked operations take 4.5 times more [S][scam].
7. **Quantum got cheaper on paper.** Google: 256-bit ECDLP with under 1,200 to 1,450 logical qubits, under 500,000 physical, minutes per key; published with a zero-knowledge proof of the estimate [S][gq]. IonQ: about 20,000 physical trapped-ion qubits, 26 days per key [S][ionq]. Zcash shipped hash-based transparent addresses (NU8, 17 Dec) and plans a quantum-safe shielded pool [S][nu8].
8. **Fast finality is live.** Solana's Alpenglow voting layer runs since 21 Oct 2026, target about 150 ms, tolerating 20% bad plus 20% offline [S][alp]. Sei's Autobahn is on a public testnet since 16 Dec, ordering under 250 ms on its own 40-node devnet [S][sei].

## 1. Area tables

Columns: best in the world (what it really is today), BHRAM honestly, what to take (licence, patents), cost to take.

### 1.1 Private money

| | Best today | BHRAM | Verdict | Take | Cost |
|---|---|---|---|---|---|
| Live private pool with years of use | Zcash: Ironwood since 28 July 2026 (fixed Orchard circuit, Halo 2, formally verified, quantum-recoverable notes, ZIP 2005) [S][orch][cb] | STARK pool, 101.8 proven bits, 158 KB, never used | **worse** in age and review, **better** on paper against quantum (hash only) | The **Orchard lesson**: turnstile per module and a public supply audit; their recovery plan for a broken pool (withdraw-only, then migrate) | none, rules only |
| Biggest anonymity set | Monero FCMP++: one of over 150 M outputs instead of 16; draft schedule pointed to activation about March 2027; stressnet fork 5 Oct 2026 [S][fcmp][H] | one of all pool notes (the tree) | **equal** in idea; Monero is curve-based | nothing new: our tree already is "all outputs" | none |
| Quantum-safe shielded | Zcash: Tachyon redesigned to hash-based (2 Dec 2026), Shielded Labs "Epoch" for late 2027 [S][cb] | hash-only STARK now | **better on paper** (earlier), unreviewed | watch Tachyon's oblivious sync; it solves the phone's scanning cost, which our pool has not measured | read, no code |
| Programmable privacy | Aztec: Ignition mainnet Nov 2025, V5 alpha with private execution July 2026 [H][azt]; Midnight mainnet 2026 [H][mid]; Aleo with a private dollar stablecoin USAD (Paxos), Feb 2026 [H][aleo] | BHRAM Script programs on from day one, private by default (language.md) | **worse**: they run; ours is a design | Midnight's explicit-disclosure rule is already in language.md; Aleo shows that **a private stable unit is what people use** | none |
| Receiver-checked proofs | Shielded CSV (known, ledger.md) | BETTER.md A | already covered | | |

### 1.2 Fast finality and consensus

| | Best today | BHRAM | Verdict | Take | Cost |
|---|---|---|---|---|---|
| Live finality | Alpenglow/Votor, ~150 ms target, live 21 Oct 2026; 20% bad + 20% offline [S][alp] | CHRONOFOLD-VOTE: one round of echoes, below 1/3 bad, 0.66 to 0.92 s by model | **worse** in latency target and proof by use; **stronger** fault bound (1/3 vs 1/5) | nothing to copy; their 20+20 is a weaker bound we should not adopt | none |
| Rotor (erasure-coded relay, one layer) | not live, unscheduled [S][alp] | stem routing, plain gossip | **worse** for big blocks | balanced fragments (below) | small |
| Multi-proposer lanes | Sei Autobahn: every validator streams its own lane, consensus cuts tips, 1.5 round trips per cut [S][sei] | packets per packer, one stream each, votes cover heads (CHRONOFOLD-VOTE) | **equal** in shape; theirs is measured on 40 nodes | their **two kinds of finality** (order vs state): BHRAM must say which it gives, and the app should show only one word, "final" | words only |
| Owned-object fast path | Sui Mysticeti v2 (Nov 2025) folded pre-consensus checks into consensus, 0.40 to 0.65 s; owned-object deadlocks still "future work" [S][sui] | the week-long freeing of a note signed twice | **better** on paper: Sui still has no protocol answer to stuck objects | | |
| Optimal one round | Pod [K, BETTER.md] | same wall | equal | | |
| Validator-run exchanges | Hyperliquid: validators voted to delist a market and settle it at a chosen price (JELLY, March 2025) [K][H][hl] | no person can name a note or a price (UPGRADES.md "What stays") | **better by rule** | keep it so; this is a selling point that is true | none |
| AI-designed consensus | EPFL "The End of Consensus Research?" (Oct 2026): an agent designed a protocol in 24 h for about $199 of tokens and its Lean work found **four unreported safety faults** in two published protocols [S][epfl] | small model checker in Rust (`docs/models/joined.rs`) | **worse**: we check small bounds only | run the same kind of harness on CHRONOFOLD-VOTE before code: a Lean safety proof of Theorems 1 to 3 | 2 to 4 weeks |

### 1.3 Offline cash, secure hardware, central-bank offline money

| | Best today | BHRAM | Verdict | Take | Cost |
|---|---|---|---|---|---|
| Central-bank offline | Digital euro: law agreed politically 10 Dec 2026; offline wallet loaded first, tap to pay, "cash-like" privacy, AML at load and unload, holding cap about €3,000, pilot 2027, issue maybe 2029 [S][deur] | bonded offline notes, chip and no-chip tiers, 6 h half-life | **different aim**: they trust a secure element and the law; we use bonds | the **load-and-unload checkpoint**: limits checked when money enters and leaves offline, not at each hop. BHRAM already does this by the bond | none |
| Hardware for offline | G+D Filia Unplugged (secure element, tokenised deposits) [H][gd]; patent EP4560554A1 seen, not read [H] | chip tier optional, bond carries the security | **better** for people without bank-grade hardware; **worse** in certification | legal check of G+D, Crunchfish, Mastercard patents before any public build | lawyer |
| Phone attestation | Android Remote Key Provisioning (short-lived keys); leaked keyboxes and remote relaying still beat attestation; Google revokes, attackers rotate [S][gsq] | `attest.rs`, App Attest real, Android made up | **equal risk**: anyone using attestation has it | treat attestation as a **limit raiser, never a proof**: the bond must cover the worst case even if every chip lies (it does today: 3x note) | none |
| Server enclaves | TEE.fail (2025): a cheap interposer on one DDR5 chip plus a kernel break defeats SGX, SEV-SNP and TDX attestation [S][tee] | BHRAM uses no server enclave | **better** by not depending on one | never add a TEE to the trust path | none |
| Quantum no-cloning cash | one-shot signatures: new constructions 2025-26 (eprint 2025/486, arXiv 2510.10899 "simple and efficient", 2609.36335 "quantum fire in the standard model") [H][oss] | versioned slot only | **equal**: nobody can use it without quantum memory | keep the slot; read 2510.10899 when quantum phones exist | none |

### 1.4 Post-quantum signatures and proofs

| | Best today | BHRAM | Verdict | Take | Cost |
|---|---|---|---|---|---|
| Standards | ML-DSA (FIPS 204), SLH-DSA (FIPS 205) final [K]; NIST round 3 of extra signatures since 14 May 2026: FAEST, MAYO, MQOM, QR-UOV, SDitH, SNOVA, SQIsign, UOV; HAWK withdrawn [S][nist3] | Ed25519 + ML-DSA-87 wallets, SLH-DSA backup; ML-DSA-65 validators | **better than most chains**: two families (lattice and hash) on every wallet | keep the hash backup; it is what survives a HAWK-style surprise in lattices | none |
| Lighter hash signatures | Zcash "Bonsai" (from SPHINCS+, 160-bit target, 7,812 B, less than half of SLH-DSA-192s) live 17 Dec 2026 [S][nu8]; Ethereum leanXMSS for votes [S][lvm] | SLH-DSA-256s backup 29,792 B; BETTER.md D one-time hash keys for votes | **worse in size** | study Bonsai's parameter choice for the backup key **only if** it gets an outside review; never a home-made parameter set | read |
| Proof systems | Ethereum Foundation: "128-bit rule" and leanVM "end-to-end formal verification" announced 3 Nov 2026 [S][lvm][H]; OpenVM: an AI auditor found a critical soundness hole (unchecked prover hint) [S][zks] | Plonky3 STARK, 101.8 bits by the 2020 bound; second verifier | **worse** in margin (102 < 128) and in verification | **the 128-bit rule** for the next pool version (FOLD-CHOICE's 270 kB "unique" variant has 132) | part of pool v3 |
| Threat clock | Google: <500,000 physical qubits, minutes per key [S][gq]; IonQ ~20,000 trapped-ion, 26 days [S][ionq] | every wallet has a post-quantum key from day one | **better** than Bitcoin, Ethereum, Solana, Monero | the **zero-knowledge disclosure** idea (Google published a proof of its estimate, not the circuit): use it for BHRAM's own bug reports (invention E) | none |

### 1.5 Light clients and networking

| | Best today | BHRAM | Verdict | Take | Cost |
|---|---|---|---|---|---|
| Phone light client | Helios (Ethereum, Rust, iPhone app) [H][hel]; committee light clients (arXiv 2410.03347) [K] | wallet light client built (row 12), phone checks with a 24-h validator root | **equal** in idea, **unmeasured** on a phone | a measured "one second on a phone" number is the north-star test; nothing to copy | measure |
| Erasure-coded broadcast | Shoup, eprint 2026/2337: one fragment per validator instead of by stake cuts the heaviest relay load from 72x to 2.2x the message (n = 200, Monad's stakes) [S][shoup]; benchmark of coded reliable broadcast (arXiv 2609.07521) [H] | plain gossip of slips and packets | **worse** for large private proofs | **Balanced MiniCast** for packets with proofs above a few kB; it fits up to 100 witnesses exactly | 2 to 3 weeks |
| Transport | QUIC (RFC 9000) [K] | check in bhram-net | not checked here | | |

### 1.6 Economics and stable value

| | Best today | BHRAM | Verdict | Take | Cost |
|---|---|---|---|---|---|
| Private stable unit | USAD on Aleo (issuer-backed dollars, private) [H][aleo] | none; the open problem of V2.md | **worse** | nothing (needs an issuer, which the owner's rules forbid) | |
| Stable value with no issuer | Stable Channels on Lightning: one side holds a dollar value, the other takes the swing, settled from the channel [H][stc]; Liquity V2: redemption at face value, borrowers set their rate [S][liqv2], **being relaunched after a "stability pool issue"** [S][liqv2]; RAI: no peg, a moving target price [K] | BHRAM Script contracts exist | **worse**: nothing designed | Stable Channels' **two-sided swap with full collateral** is the only shape that keeps "no promise"; invention B | design |
| Fees and emission | Zcash NU7 (5 Nov 2026) recycles 60% of fees into future rewards and cut block time threefold [H][nu7] | 50% burn, 10% insurance, 40% validators; 3.69% of the remaining supply | **different**, fixed by the owner | none | |

### 1.7 Recovery and human safety

| | Best today | BHRAM | Verdict | Take | Cost |
|---|---|---|---|---|---|
| Against force | Haven-style: big transfers need a second live verifier; changing the verifier waits 24 h; experts: discretion works best, decoy wallets unproven, a victim who complied was still hurt because the robber assumed more [S][panic] | dormant safe (24 h, cancel key, fixed recovery address), allowance, 7-day recovery | **equal on paper**; nobody, us included, has data | invention C: make the limit **visible and checkable to the robber**, because the harm comes from his doubt | design |
| Against scams | banks: "confirmation of payee" [K]; nothing in self-custody at scale | four payment states, no undo | **worse** for a person who is talked into paying | a cooling window for first large payment to a new payee, owner's choice (invention C) | design |
| Inheritance | timelocked heir paths (Liana, Casa) [K] | backup key + recovery wait + dormant safe | **equal** | an heir path is a template of the dormant safe: "after 365 days of no signature, the heir key may start recovery" | small |
| Seed generation | Coldcard failed silently for five years [S][cold] | 24 words from the app's random source | **unknown**: not reviewed against this | fail-closed entropy with three sources (invention D in section 4.4 is not needed: this is plain engineering, item W3) | small |

### 1.8 Formal verification and AI auditing

| | Best today | BHRAM | Verdict | Take | Cost |
|---|---|---|---|---|---|
| Verified pools and VMs | Ironwood "formally verified" [S][orch]; leanVM end to end [S][lvm]; PQ-Zcash note 000012 Lean-generated circuits (FOLD-CHOICE) | two independent verifiers, tests, small model checkers | **worse** | a machine-checked spec of the three laws and of the pool's statement, in Lean; the two verifiers then check against it | 4 to 8 weeks |
| AI auditors | zkSecurity's zkao found a critical OpenVM bug after 9.5 h; plain LLM scans found none; **an AI-written proof of concept that passes is weak evidence** [S][zks]; Big Sleep and CodeMender (Google) [H][cm]; Mythos (restricted, ~50 partners) [S][glass] | the six attack teams of CHECKLIST stage 4 | **equal in plan**; needs the method | run AI audit campaigns per crate with the rule that a finding counts only with a running example (already the house rule) and with the **module map first** (what each part assumes from another), as zkSecurity advises | compute cost |

### 1.9 Where money was really lost (2025-2026), and what BHRAM has against it

| Loss | Cause | BHRAM today | Gap |
|---|---|---|---|
| Binance $6.3 B (Oct 2026) [S][bin] | signing systems compromised; delegation feature widened power | no hot wallet of ours; but every exchange that lists BHRAM will have one | **app and wallet must show what is signed, in words** (clear signing); spending limits by default |
| Bybit $1.5 B (Feb 2025) [K] | signers' web interface replaced; blind signing | desktop app is ours | reproducible builds; the app shows the decoded payment, never a hash to approve |
| Drift $285 M (Apr 2026) [S][drift] | pre-signed approvals that never expire | **pool payments may carry `valid_until = 0`** (FOLD-CHOICE 7.2) | every signed thing expires (W5) |
| Liquid $320 M (Sep 2026) [S][liq] | proof cache key missing context; fix not released | supply equation per block; turnstile in pool | any verification cache must key on the **whole statement**; repair releases must be fast (W10) |
| Orchard (May 2026, no loss found) [S][orch] | circuit soundness bug | turnstile; two verifiers from one spec | both verifiers share a wrong spec: W2 |
| Coldcard ~$130 M (Jul 2026) [S][cold] | silent fallback to weak randomness | not reviewed | W3 |
| Ledger reseller implant ~$90 M (Oct 2026) [S][bm] | supply chain copied words | 24 words typed on screens | backup split and dormant safe limit the damage; nothing stops a bad device |
| KelpDAO bridge ~$292 M [S][bm] | one verifier on a bridge | zones: BLOCKER C1 open | C1 is exactly this risk |
| YU (Sep 2025) [S][yu] | mint function abused, 120 M unbacked | linear coins, supply law | equal |
| Wrench, $30 M+ H1 2026 [S][wrench] | people found and hurt | dormant safe | invention C |
| Scams $17 B (2025) [S][scam] | people persuaded | none | invention C |

