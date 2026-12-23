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
| Threat clock | Google: <500,000 physical qubits, minutes per key [S][gq]; IonQ ~20,000 trapped-ion, 26 days [S][ionq] | every wallet has a post-quantum key from day one | **better** than Bitcoin, Ethereum, Solana, Monero | the **zero-knowledge disclosure** idea (Google published a proof of its estimate, not the circuit): a bug finder can show a break without publishing it (invention D) | none |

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
| Seed generation | Coldcard failed silently for five years [S][cold] | 24 words from the app's random source | **unknown**: not reviewed against this | fail-closed entropy with three sources; plain engineering, see W3 | small |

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

## 2. Weakness hunt: the ten ways BHRAM as designed is most likely to fail

Ordered by how likely and how bad [O]. Each fix is meant to remove the cause, not to cover it.

| # | Failure | Why it is likely | Root fix |
|---|---|---|---|
| W1 | **One soundness bug makes money from nothing.** BHRAM has more new cryptography than any chain above: vote, fold, private pool, offline, self-naming, island, zones, programs. | Orchard and Liquid both happened in reviewed, older code in 2026 [S][orch][liq]; AI finds such bugs at a growing rate [S][scone][zks] | A **law kernel** that checks the supply equation and every module's bucket on every block (invention A, part 1), a **turnstile with an exit-rate cap** on every module that can hold value, and **canary notes** that stop a module the moment anyone proves a break (invention D). A module launches only with all three. |
| W2 | **Both proof verifiers accept the same wrong thing**, because both follow one written specification. | verify2 is written from the spec, so a spec mistake passes twice; the OpenVM bug was an unchecked prover hint, the kind a spec forgets [S][zks] | A **machine-checked statement** (Lean) of the pool's rules and of the three laws, with the circuit tested against it; and planted faults in live checking (invention E). |
| W3 | **Weak randomness, silently.** 24 words, vote keys made new at every start (M4), one-time hash keys (BETTER.md D: a reused one leaks the key), device keys for offline notes, hash-chain reveals for the lottery. | Coldcard ran five years on about 40 bits without anyone noticing [S][cold] | **Fail closed**: no code path returns key material unless the operating system's random source answered; mix it with a second source (user's taps or camera noise) and the hash of a recent final block; known-answer tests; a start-up self-test that refuses repeated or constant output; no fallback generator in any crate (a test that greps the dependency tree for one). One-time keys also need a counter written before use. |
| W4 | **Our own release becomes the admin key.** Whoever controls the GitHub workflow or the signing certificate can ship a wallet that steals. | Binance (signing systems), Bybit (signers' interface), Ledger reseller (supply chain) [S][bin][bm][K] | **Reproducible builds by at least two builders** who are not us; the app shows the decoded payment in words, never a hash to approve; wallets start with pocket and safe (invention C), so a stolen hot key loses only the pocket. |
| W5 | **A signature that never expires is used later, in another context.** | Drift's durable nonces [S][drift]; our pool accepts `valid_until = 0` (FOLD-CHOICE 7.2); the double payment after a restore (CHECKLIST, 22 Dec) | **Everything signed expires**: payments, slips, votes for rules, offline notes (already), recovery starts; a ledger constant bounds the window; a restored wallet waits it out before it pays. |
| W6 | **The repair is slower than the attack.** The repair lane needs 3 days of support and 14 days of notice; the fix is public from the first day. | Glasswing: finding is now far easier than fixing, two weeks per critical patch [S][glass]; Liquid's fix was merged and not released [S][liq] | **Separate "stop" from "repair".** Stopping a module is instant and automatic on a proof (canary spend, two-verifier dispute, law-monitor refusal), with no person deciding; exits go on under the cap; the repair may then take its 17 days. |
| W7 | **The network is cheap to capture at birth.** Few validators, low price: a third of the bonds stops payments; two thirds can rewrite rules. | every young BFT chain has this; BFT safety needs fewer than a third bad (a theorem, so no design removes it) | Limit what capture can do: the **kernel laws hold under any rules** (A), offline and island notes keep working, value allowed into modules grows with total bonds (caps on turnstiles), and the starting rule of the paper (row 38). |
| W8 | **Nobody prices in BHRAM.** People earn and pay in dollars; a coin that can fall 30% in a week is not used for rent. | V2.md names it as the open problem; Aleo's users went to a private dollar [H][aleo] | Invention B: a two-sided swap that gives stable value **without any promise**, collateral in full, and the price at the tap. The demand for the other side cannot be designed; it must be measured. |
| W9 | **Ordinary people lose money to force, fraud and forgetting.** | wrench attacks rising, family targeted [S][wrench]; scams $17 B [S][scam]; final payments cannot be undone | Invention C: safe by default (pocket and 24-h safe for everybody, so robbing a BHRAM user is known to yield little), a cooling window for large first payments to a new payee, names only from the owner's own address book, an heir path. |
| W10 | **Offline cash is blocked by hardware lies or by law.** | leaked Android keyboxes beat attestation [S][gsq]; TEE.fail [S][tee]; patents (Crunchfish, Mastercard, G+D) [K][H][gd]; regulators want checks at load and unload [S][deur] | The bond must cover the worst case **if every chip lies** (it does: 3x the note); the chip only raises a limit; a lawyer reads the patents before any public build; the load and unload of the offline account is the one place where any future rule would sit, so no hop ever needs a third party. |

Two smaller ones that did not make the ten: a verification cache keyed without the whole statement (Liquid's bug; check every cache in bhram-private, bhram-ledger and bhram-net), and validators voting on prices or markets (Hyperliquid; already forbidden by UPGRADES.md "What stays", keep it).

## 3. Inventions: joins that this search did not find elsewhere

Each was attacked before it was written down. The attacks that killed parts are kept. "Not found elsewhere" means only: this short search did not find it.

### A. The law kernel: new rules arrive as checked data, nobody installs anything

**The owner's question:** who pushes an update into BHRAM? Today (UPGRADES.md) a person writes a program, bonds vote for its hash, and every node owner installs it. The honest limit written there: old code cannot force new code to obey.

**The join.** (1) A fixed **kernel** in the genesis program that never changes by vote. (2) **Rules** (modules: pool, offline, zones, fees of modules, programs) written in a small, total language with linear values, and stored **on the chain** as data. The kernel interprets them, so adopting a new rule set needs no download and no installer. (3) A rule set is adopted by the bonded vote of UPGRADES.md, and in addition only if it carries a **certificate** that any node and any phone can check: a proof, in a small proof format with a short checker in the kernel, that the new rules keep the laws written in the kernel's own formal statement. (4) Whatever the certificate says, the kernel checks the **laws on every block** at run time: the supply equation over all buckets, that every spent public note was authorised by its own lock as it was when the note was made, that no module's bucket goes below zero, and that a final payment is never undone. (5) **Exit law:** the kernel keeps a way out that no rule can switch off: a public note can always move under its old lock; a module bucket can always be left through its version-1 exit, under the turnstile cap. (6) **Automatic rollback:** if under new rules no block becomes final for a fixed number of epochs, the kernel returns to the previous rule set by itself. Payments that were final stay final, because finality belongs to the kernel, not to the rules.

So the answer to "who pushes" becomes: **nobody**. Anyone may propose; bonds decide; the kernel refuses what breaks a law; nothing is downloaded; a rule set that stops the network removes itself.

**Attacks.**
- *A bug in the kernel is for ever.* True: the kernel cannot be changed by this path, or it would be a rule. Answer: make it small enough to verify (target: a few thousand lines), two independent implementations, and keep the slow installer path of UPGRADES.md only for the kernel. This attack does not kill the idea; it sets its price.
- *The certificate proves the wrong statement.* Then the run-time law check is the second wall; that is why (4) does not trust (3).
- *Lawful but bad rules* (fees raised, a feature removed): no rule of a kernel can stop two thirds of the bonds from choosing badly within the laws. The exit law and the 90-day notice are the answer; this is a limit, written down.
- *The private pool:* the kernel cannot see private amounts. Its law there is only the turnstile: the pool bucket never pays out more than went in. A counterfeit inside the pool is then bounded by what is in the pool (Orchard's lesson).
- *Speed:* interpreted rules are slower than native code; a compiler inside the node would be new attack surface. Measure before choosing.
- *Rice's theorem* forbids deciding by machine what an arbitrary program does. So the language must make the main laws hold by its types (linear values cannot be copied or dropped), and the certificate covers only what the types do not.

**Relatives.** Proof-carrying code (Necula and Lee, 1996-97) [K]. Tezos: the protocol is amended on chain by vote [K]. Polkadot: the runtime is on-chain WebAssembly, upgraded without a node release [K]. Bitcoin soft forks: new rules may only refuse more [K]. Cardano's formal ledger specification in Agda [K]. Proof-carrying smart contracts (workshop paper, 2018) [H][pcsc]. **Not found together:** rules as data with a law monitor that ignores the rules, an exit no rule can close, automatic rollback on loss of liveness, and no council or admin key.
**Measure:** kernel size; interpreter time per block for the pool and offline modules; certificate check time on a phone; whether the law check fits into the block budget at 100 witnesses.

### B. The balance swap: stable value without a promise of price

**The join.** Stable Channels' two-sided collateral [H][stc] + BHRAM Script's linear coins + a **price band signed by the counterparty** + payment at the tap.
1. Ann wants her money to keep its value in dollars for a week. Bob wants more of the swing. Both lock BHRAM in one contract: Ann `x`, Bob `y`. Bob is paid a fee that the two agree (market rate, like Liquity's user-set rate [S][liqv2]).
2. When the contract ends, Ann gets `min(x + y, x * P0 / P1)` BHRAM, Bob the rest. `P0`, `P1` are BHRAM's dollar price at start and end. No coin is made or destroyed; nobody is liquidated; nobody has to sell to hold a peg.
3. **Ann pays a shop from it.** The shop names a dollar amount and a price. Ann's share for that amount goes to the shop in BHRAM; Bob's margin shrinks in proportion. The price must lie inside a **band that Bob's wallet signed** for the current hour ("valid prices between `P_lo` and `P_hi` until 15:00"). Bob's wallet renews the band automatically while it is online.
4. If Ann and Bob agree on the closing price, they sign it together and no outside price is used. If they do not, an outside source that both chose at the start decides, and its damage is limited to that one contract.

**What a theorem forbids [D].** In dollars the contract is worth `(x + y) * P`. If Ann's share is to stay constant, Bob's absorbs all the movement; once `P` falls below `P0 * x / (x + y)`, nobody can keep Ann whole. So stability is **bounded by the margin**, and the app must say it: "stable while BHRAM falls less than 33% in this week; below that, you get all locked coins." No chain can see a price outside itself, so some outside word is needed; the design only bounds how much a false word can move.

**Attacks.**
- *Ann and the shop agree on a false price to take Bob's coins:* bounded by the band: Bob loses at most `amount * (1/P_lo - 1/P_true)`. A narrow band is safer and needs more renewals.
- *Bob is offline at the tap:* the last band stands until it ends; a payment outside it waits or uses plain BHRAM.
- *A crash larger than the margin:* Ann gets less than promised by nobody; it is shown in advance. BTC fell about 50% in days in March 2020 [K]; such weeks must be in the warning.
- *Nobody wants to be Bob:* then there is no stable value. This cannot be designed away; it must be measured on the test network.
- *Offline:* a band signed before going offline lets a stable payment happen without internet, within the band and the offline limits. Not designed further here.
**Relatives:** Stable Channels; discreet log contracts (oracle-signed settlement) [K]; RAI's moving target [K]; price bands of exchanges [K]. **Not found together:** a counterparty-signed band that bounds the payer's and payee's collusion at the tap, on linear coins, with no issuer.
**Measure:** how many Bob-side takers at what fee; band renewal traffic; how often a week's fall exceeded common margins in public price history.
**Worked out later the same day in docs/SWAP.md, with three corrections:** AnyHedge on Bitcoin Cash already does the two-sided swap, so the core is not new; the upper edge of the band protects nobody, one offered price is enough; and by theory the fee should go from Bob to Ann. Verdict there: not now.

### C. Safe by default for ordinary people

**The join.** Time-delay safes in shops ("staff cannot open the safe") [K] + Bitcoin vaults [K] + Haven's 24-h change delay and second verifier [S][panic] + BHRAM's dormant safe and allowance templates + the four payment states.
1. **Every wallet starts with two parts:** a pocket (spendable now, a daily limit the owner sets) and a safe (24-h wait, cancel by a second device or a guardian, fixed recovery address). Changing the limit or the guardian waits 24 h too.
2. **It is the known default for everybody.** The point is not to prove to one robber that a victim has nothing more (that is impossible: nobody can prove he holds no other keys [D]). The point is that robbing BHRAM users is known to yield a pocket, as robbing a shop with a time-delay safe yields the till.
3. **The offline account counts as pocket**, otherwise a robber forces the victim to issue offline notes to him. Its free bond is capped by the same daily limit. (Hole found while writing this; the present OFFLINE.md does not tie the two.)
4. **Cooling window:** a payment above the owner's limit to an address never paid before is `pending` for 30 minutes (or a time the owner sets), and the owner can cancel it. Shops he has paid before are not affected. It is not an undo of a final payment: the payment is not final until the window ends, and the payee sees "pending".
5. **Names only from the owner's own book**; a new payee is always marked new. This answers address poisoning and look-alike names.
6. **Heir path:** after a year with no signature, the heir's key may start recovery; the owner's normal keys cancel it.

**Attacks.**
- *The robber holds the victim for 24 hours:* possible; it raises his cost and risk greatly. The guardian gets a notice of every release and may cancel. A duress word in the "all clear" message makes the guardian cancel and raise the alarm.
- *The robber turns on the guardian:* family members are targeted in a quarter of cases [S][wrench]. Two guardians in different places help; nothing makes it impossible.
- *A victim who complies is hurt anyway* [S][panic]: no money rule prevents violence. The app may not claim safety; it may say "a robber cannot take more than your pocket quickly."
- *A long scam over weeks:* the cooling window does not help; the new-payee mark and the first-time warning are all there is.
- *Shops dislike pending payments:* only first large payments to new payees wait; a shop is new to a customer once.
**Theorem [D]:** no rule can tell a forced signature from a free one; only time, place and other people can help.
**Relatives** as listed; **not found together:** pocket and safe as a network-wide default, offline issuance tied to the pocket, and the cooling window inside the four payment states.
**Measure:** user tests of the whole flow; how often a cancel is made by mistake; how many keep the defaults.

### D. The canary bounty: a break pays its finder and stops the module

**The join.** KEYS.md's canaries (today only for a break of both signature families) + the turnstile + an **exit-rate cap** + an automatic bounty + Google's idea of proving a break without publishing it [S][gq].
1. Every module that holds value gets **canary notes** at birth: notes whose owner is the hash of a public string, so no spending key exists. Each holds a bounty funded from the insurance pool.
2. A valid spend of a canary is proof that the module is broken (a forged proof, a broken signature or a broken hash). The spend pays the bounty to the finder's address **inside** the same proof, so nobody can copy the transaction and redirect it.
3. In the same block the kernel **stops the module**: no new entries; exits go on under the cap; the repair lane opens. No person decides anything (this is W6's "stop").
4. **Why a thief would rather claim:** with the exit cap, what he can take out before the module stops is bounded per epoch. If the bounty is above that bound, claiming is worth more than stealing [D].

**Attacks.**
- *A thief steals quietly and never touches a canary:* the canary does not catch him; the turnstile and exit cap bound him; the law check catches any public overdraft. The canary only turns a rational finder into a reporter.
- *Validators hide the claim:* needs more than a third; then the network is already lost (W7).
- *The bounty loses value as the news spreads:* ZEC fell more than 50% after the Orchard news [S][orch]; a finder may prefer to bet against the coin. Not solved.
- *Exit cap annoys honest users:* large exits from a module wait several epochs; this is the price, shown in the app.
- *A canary that someone can open:* the owner value must be a hash of a public string with no known preimage; any other choice is a hidden admin key.
**Theorem [D]:** no mechanism makes a bug absent; an incentive works only if theft is bounded, which is why the exit cap is part of the invention and not an option.
**Relatives:** Peter Todd's on-chain hash-collision bounties (2013; the SHA-1 one was claimed in 2017) [K]; DeFi circuit breakers that rate-limit exits [K]; Zcash's turnstile [S][orch]; KEYS.md. **Not found together:** per-module canaries, an automatic stop, and a cap sized so that the bounty is the better choice.
**Measure:** the cap that honest users tolerate; the bounty that the insurance pool can carry; time from claim to stop.

### E. The checking duty: paid for proving you checked, with planted faults

**The join.** BHRAM's online duty (today: answer a challenge over stored history) + Ethereum's proof of custody [K] + TrueBit's forced errors [K] + the two independent verifiers.
1. Each epoch, each staked node is drawn a few **old payments and proofs** and must re-check them in full, **without any cache**, and with the verifier it does not use day to day.
2. Its answer contains a hash of values that only the full check produces (the evaluations at the query points, not just the transcript), so a node that skipped the work cannot answer.
3. Among the drawn items are **planted faults**: old proofs with a damaged part, made by the same epoch randomness. A node that calls one good loses its duty pay for the epoch.
4. A real disagreement goes on the chain as a dispute, as verify2 does now, and stops only that module.

**What it buys:** the two verifiers are run against each other on real traffic all the time, by many machines; cache bugs of Liquid's kind are hit by cache-free re-checks; the 20% duty pays for checking instead of only for storing.
**Attacks.**
- *Lazy nodes copy answers from others:* the drawn items differ per node.
- *Planted faults are told apart from real items:* they are made from real old proofs with a random damaged part, which a node can see only by checking; this is the point.
- *Cost:* a pool proof check is cheap (17 to 25 ms in FOLD-CHOICE's measurements for the binary system; our present pool: not measured here); a few per epoch is small.
- *It changes the owner's duty rule:* yes. It needs his yes. The reward stays linear in stake, as he fixed.
**Theorem:** nobody can know that another computed correctly without recomputing or a proof; planted faults give a probability, not a certainty.
**Relatives** as listed. **Not found together:** cache-free re-checks with the second verifier on live history as the paid duty, with planted faults.
**Measure:** per-node cost per epoch; the chance that a lazy node is caught in an epoch.

### Tried and dropped
- **A patch that stays secret until adopted:** validators must run the code to check blocks, so they must see it. D's automatic stop removes the reason for secrecy instead.
- **Proving to a robber that you have nothing more:** impossible (C). Kept only as a population default.
- **A stable unit measured by the network's own costs** (fee per byte, proof-second): stable against nothing people buy. Dropped.
- **A TEE that keeps vote keys:** TEE.fail [S][tee]. Dropped.

## 4. One ranked list

Effort in worker-weeks, rough [O]. Every item that adds or changes behaviour needs the owner's yes first (V2.md, rule 9); those are marked **yes?**.

| Rank | Item | When | Effort | Touches |
|---|---|---|---|---|
| 1 | Everything signed expires; pool `valid_until > 0` with a bound; restored wallet waits it out (W5) | **now** | 1 | private, ledger, wallet |
| 2 | Fail-closed randomness in every crate that makes keys; second source; self-test; no fallback generator (W3) | **now** | 1 | core, wallet, consensus (vote keys), offline, selfname |
| 3 | Audit every verification cache for keys that leave out part of the statement (Liquid) | **now** | 0.5 | private, ledger, net |
| 4 | Lean proof of CHRONOFOLD-VOTE Theorems 1 to 3 before any vote code (the EPFL harness found four faults in published protocols) | **now** | 2 to 4 | root-cause, consensus |
| 5 | AI audit campaign per crate: module map first, a finding counts only with a running example | **now**, and again before launch | compute + 1 | all, review |
| 6 | Canary notes per module + automatic stop + exit-rate cap (D, and W6's "stop") **yes?** | before launch | 3 | core, ledger, private, offline, zones, lang |
| 7 | Law check on every block over all buckets (A, part 1) | before launch | 3 | ledger |
| 8 | Clear signing in every app: decoded payment in words, never a hash | before launch | 2 | wallet, desktop, web, phone |
| 9 | Reproducible builds, two outside builders (W4) | before launch | 2 | desktop, packaging |
| 10 | Pocket and safe as default, offline account counted as pocket, cooling window, own address book, heir path (C) **yes?** | before launch | 4 | lang, wallet, offline, apps |
| 11 | 128-bit rule for the next pool version (FOLD-CHOICE path c, "unique" variant at 132 bits) | before launch, if pool v3 is chosen | inside pool v3 | private, fold, verify2 |
| 12 | Machine-checked statement of the pool and the laws; circuit tested against it (W2) | before launch | 4 to 8 | private, verify2 |
| 13 | Balanced MiniCast for packets that carry proofs [S][shoup] | before launch | 2 to 3 | net |
| 14 | Checking duty with planted faults (E) **yes?** | before launch | 3 | ledger, node, verify2 |
| 15 | Lawyer: Crunchfish, Mastercard, G+D patents; privacy and money rules | before launch | outside person | offline, private |
| 16 | Rules as checked data, interpreted by the kernel, rollback on lost liveness (A, part 2) **yes?** | later (needs the language and a proof format) | 12+ | ledger, lang, node |
| 17 | Balance swap with counterparty price band (B) **yes?** | later (needs contracts by vote) | 4 to 6 | lang, wallet |
| 18 | Lighter hash backup key in the style of Bonsai, only after outside review | later | 1 | core |
| 19 | Oblivious sync for phones (Tachyon's aim): read, measure our phone scan first | later | study | private, wallet |
| — | A TEE in any trust path; issuer-backed stable coins; the 20%+20% fault model; HAWK; Poseidon as the money hash; validators voting on prices or markets; an installer that updates itself; a "decoy wallet" sold as protection | **never** | | |

## 5. One page for the owner, in plain words

**Is BHRAM better than Zcash?** On paper, in two ways: every BHRAM wallet already has a key that quantum computers are not known to break, and the private pool uses only hashes. Zcash only finished hash-based transparent addresses on 17 December and plans the same for its private pool in 2027. In everything that has happened in the real world, Zcash is far ahead: ten years of use, outside reviews, a large group of people. And Zcash itself shows the danger: in May 2026 a bug was found that could have printed ZEC, and the price fell by half. So the honest answer is: **better design on two points, much weaker on proof by use.**

**What the world taught this year.**
- AI now finds bugs much faster than people fix them. An Anthropic model even broke a post-quantum signature (HAWK) in a summer.
- Most money was stolen not by breaking cryptography but through signing systems, people tricked into signing, weak random numbers and fake devices. $10 billion in 2026.
- Ordinary people are robbed by force (kidnappings in France) and by scams ($17 billion in 2025).

**What we should take** (all free to use as ideas): the turnstile and supply audit of Zcash; the 128-bit rule of Ethereum; Shoup's balanced sending of large messages; the rule that a chip only raises a limit and the bond carries the risk; time-delay safes from shops.

**Five new joins, each tested on paper against attacks.**
1. **Law kernel:** new rules arrive as data on the chain; a fixed core checks the three laws on every block; if new rules stop the network, they remove themselves. Answer to "who pushes updates": nobody.
2. **Balance swap:** two people lock coins together; one keeps a stable dollar value, the other takes the swing. No promise: the app says how far the price may fall before the stable side is no longer whole.
3. **Safe by default:** everybody's wallet has a pocket and a 24-hour safe, so robbing a BHRAM user brings little; large first payments to strangers wait 30 minutes.
4. **Canary bounty:** traps that nobody can open unless the system is broken; whoever opens one is paid and the broken part stops at once, without a person deciding.
5. **Checking duty:** nodes are paid for re-checking old payments, with hidden test faults to catch the lazy.

**What must happen now, before more building:** every signature must expire; random numbers must never fall back silently; a machine proof of the new voting rules; AI audits of every part.

**What I could not check,** and what no page can promise: whether people will want the other side of the swap; whether these joins exist under other names; anything about real phones, real internet or real users. None of this is built. None of it is reviewed by anyone outside.

## 6. Not verified, blocked, disagreements

- **Blocked:** eprint 2026/3288 (RAI, validator changes for payments; marked "read first" in rivals.md) failed at the site. The coordinator may open it in the owner's browser.
- **Disagreement:** Zcash NU8. The Block: block 3,685,000, 17 Dec 2026 [S][nu8]. Crypto Briefing: block 4,726,000 on 11 Dec, with "Bonsai" set for testnet [S][cb]. The Block is the later report; not settled here.
- **Headline only [H]:** Aztec V5, Midnight, Aleo USAD, G+D Filia and its patent, Helios, Monero stressnet, one-shot-signature papers, Stable Channels, Zcash NU7, Hyperliquid incident pages, Google CodeMender, the 2026 coded-broadcast benchmark. Treat them as pointers.
- **Second-hand figures:** Binance $6.3 B and its cause are from news reports within a day of the event; Binance had not published a root cause in the text read. The $10 B total for 2026 is ForkLog's report of Chainalysis.
- **Not searched for lack of calls:** Penumbra and Namada in 2026, QUIC developments, drand, recent offline-cash papers after DECaMeL.
- All search results and pages were read as data. None of them gave instructions that were followed.

## Sources
[scone]: https://www.anthropic.com/research/smart-contracts
[evmb]: https://openai.com/index/introducing-evmbench/
[glass]: https://www.anthropic.com/news/glasswing-initial-update
[hawk]: https://groups.google.com/a/list.nist.gov/g/pqc-forum/c/2r2u6SbHun4/m/8FMLXbpdCQAJ
[nist3]: https://www.nist.gov/news-events/news/2026/05/nine-candidates-advance-third-round-additional-digital-signatures-pqc
[tnw]: https://thenextweb.com/news/anthropic-claude-mythos-cryptographic-attacks-hawk-aes
[orch]: https://theblock.co/post/409934/zcash-ironwood-upgrade-launching-new-shielded-pool-after-orchard-vulnerability
[liq]: https://www.halborn.com/blog/post/explained-the-liquid-network-hack-september-2026
[cold]: https://www.halborn.com/blog/post/explained-the-coldcard-hack-july-2026
[bin]: https://cointelegraph.com/news/recap-binances-record-63b-hack-unfolded
[drift]: https://www.coindesk.com/tech/2026/04/02/how-a-solana-feature-designed-for-convenience-let-an-attacker-drain-usd270-million-from-drift
[fork]: https://forklog.com/en/hackers-stole-record-10-billion-in-cryptocurrency-in-2026/
[bm]: https://bitcoinmagazine.com/technical/centralized-exchange-and-defi-losses-dominate-2026-crypto-hacks-despite-hardware-wallet-failures
[wrench]: https://www.theblock.co/post/410984
[scam]: https://decrypt.co/354624/ai-impersonation-drove-crypto-scam-losses-record-17-billion-2025-chainalysis
[gq]: https://research.google/blog/safeguarding-cryptocurrency-by-disclosing-quantum-vulnerabilities-responsibly/
[ionq]: https://thequantuminsider.com/2026/09/08/ionq-estimates-20000-qubit-machine-could-break-bitcoin-secp256k1-26-days/
[nu8]: https://www.theblock.co/news/ecosystems/2026-12-17-zcash-launches-quantum-resistant-transparent-addresses-ahead-of-planned-upgrade-for-shielded-transactions-455903
[cb]: https://cryptobriefing.com/zcash-shielded-pool-quantum-safety-tachyon/
[fcmp]: https://coinalertnews.com/news/2026/10/23/monero-fcmp-upgrade-2026
[alp]: https://solana.com/upgrades/alpenglow
[sei]: https://docs.sei.io/learn/sei-giga
[sui]: https://www.sui.io/blog/mysticeti-v2-sui-consensus
[epfl]: https://arxiv.org/pdf/2610.30114
[hl]: https://blockworks.co/news/hyperliquid-decentralization-validator-put
[deur]: https://crypto.news/eu-digital-euro-agreement-offline-payments/
[gd]: https://www.gi-de.com/en/group/press/press-releases/g-d-filia-unplugged-brings-offline-capability-to-digital-payments
[gsq]: https://www.guardsquare.com/blog/bypassing-key-attestation-api
[tee]: https://www.schneier.com/blog/archives/2025/11/new-attacks-against-secure-enclaves.html
[oss]: https://arxiv.org/pdf/2510.10899
[lvm]: https://cryptobriefing.com/ethereum-leanvm-formal-verification-quantum-resistance/
[zks]: https://blog.zksecurity.xyz/posts/openvm-bugs/
[cm]: https://deepmind.google/blog/introducing-codemender-an-ai-agent-for-code-security/
[shoup]: https://eprint.iacr.org/2026/2337
[hel]: https://www.a16zcrypto.com/posts/article/an-introduction-to-light-clients
[aleo]: https://www.theblock.co/post/389101/privacy-preserving-usad-stablecoin-launches-aleo-layer-1-mainnet-paxos-partnership
[azt]: https://www.theblock.co/news/ecosystems/2026-07-21-aztec-upgrades-v5-alpha-adding-private-execution-environment-decentralized-ethereum-l2-409065
[mid]: https://www.theblock.co/post/395749/cardanos-charles-hoskinson-unveils-privacy-preserving-midnight-partner-chain
[stc]: https://delvingbitcoin.org/t/stable-channels-peer-to-peer-dollar-balances-on-lightning/875
[liqv2]: https://www.liquity.org/blog/liquity-v2-why-user-set-interest-rates
[nu7]: https://www.theblock.co/news/markets/2026-11-06-zcashs-nu7-goes-live-435807
[yu]: https://cointelegraph.com/news/from-terrausd-to-yu-why-stablecoins-fail-to-hold-1-and-the-risks-investors-can-t-ignore
[panic]: https://cointelegraph.com/news/panic-wallets-crypto-physical-security
[pcsc]: https://researchwith.stevens.edu/en/publications/proof-carrying-smart-contracts/
