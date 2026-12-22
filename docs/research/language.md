# BHRAM Script: research and proposal (22 Dec 2026)

**[S]** sourced, **[D]** derived, **[O]** opinion. Unmarked table cells are [D]; section 3 design choices are [O]. Sources were read as page extracts, not full papers.

**Answer [O]:** Build it: a small language where coins are physical-like objects, contracts have no hidden powers, and the wallet shows a guarantee the network enforces. It can remove many bug classes, not all theft.

## 1. Where money is really lost

- H1 2026: code exploits were 60% of 207 incidents but a small share of $972M; infrastructure and operational failures were about 76% [S: [TRM](https://trmlabs.com/resources/blog/h1-2026-crypto-hacks-reach-record-high-as-losses-fall-below-usd-1-billion)].
- 2026 to 14 Dec: $9.62B, about two-thirds from Binance [S: [CertiK, reported](https://unchainedcrypto.com/certik-puts-2026-crypto-hack-losses-at-9-62-billion-two-thirds-from-the-binance-hack/)]. Its $7.76B "exploits" probably include Binance, so that is not a contract-bug figure [D].
- 2024, by class: access control $953M, logic $63M, reentrancy $35M, of $1.42B [S: [OWASP 2025, reported](https://cybersecuritynews.com/owasp-top-10-2025-smart-contract/)]. OWASP 2026 puts access control, business logic and oracles first, reentrancy eighth [S: [list](https://cybersecuritynews.com/owasp-smart-contract-top-10-2026/)].
- AI models exploited 207 of 405 past-hacked contracts in simulation [S: [Anthropic](https://www.anthropic.com/research/smart-contracts)].

## 2. What each language taught

| Language | Removed or reduced | What remained |
|---|---|---|
| Solidity, Stylus | Little by design; Stylus still advises [checks-effects-interactions and explicit overflow checks](https://docs.arbitrum.io/stylus/best-practices/security) [S] | Every class. New Stylus activations [paused in October](https://en.cryptonomist.ch/2026/10/03/arbitrum-stylus-activation-pause/) over hand-made WASM [S] |
| Vyper | Simpler code, reentrancy locks | The [compiler broke the lock](https://hackmd.io/@vyperlang/HJUgNMhs2) [S]; [over $47M](https://cointelegraph.com/news/curve-finance-pools-exploited-over-24-reentrancy-vulnerability) reported |
| Move | [Copying or dropping assets](https://move-book.com/reference/abilities.md) [S] | Arithmetic (Cetus), [oracle authorisation](https://www.halborn.com/blog/post/explained-the-typus-finance-hack-october-2025), [unreviewed upgrades](https://www.theblock.co/amp/post/370273/nemo-protocol-unaudited-code-exploit); reentrancy [returned on Aptos](https://dedaub.com/blog/aptos-reentrancy/) with dynamic calls [S] |
| Cadence | Same, in types | Runtime type confusion [copied resources](https://flow.com/post/dec-27-technical-post-mortem): $3.9M [S] |
| Clarity | [Reentrancy, unbounded loops, silent overflow](https://docs.stacks.co/learn/clarity); gives post-conditions [S] | Borrowed authority: [ALEX](https://www.halborn.com/blog/post/explained-the-alex-protocol-hack-june-2025), [$8.3M](https://www.theblock.co/post/357368/stacks-based-alex-lab-to-reimburse-users-after-8-3-million-exploit) [S] |
| Scilla, Pact | [Calls mid-transition](https://arxiv.org/pdf/1801.00687); [Turing-completeness](https://github.com/kadena-io/pact) [S] | Adoption: Pact's repository is archived; Zilliqa is [moving to EVM only](https://crypto.news/binance-backs-zilliqa-evm-migration-as-legacy-zil-network-is-retired/) [S] |
| Plutus, Aiken | [Surprise fees and outcomes](https://docs.cardano.org/about-cardano/learn/transaction-costs-determinism) [S] | [Double satisfaction](https://developers.cardano.org/docs/developers/curriculum/smart-contracts/security/vulnerabilities/double-satisfaction/): one payment satisfies two contracts [S] |
| Simplicity | [Loops; has Coq semantics and static cost](https://arxiv.org/abs/1711.03028) [S] | Wrong specification [O] |
| Daml | [Obligations without consent](https://docs.daml.com/concepts/ledger-model/ledger-integrity.html) [S] | Keys, wrong business terms [O] |
| Sway | Rust-like safety | Its compiler [exposed internal methods](https://immunefi.com/blog/bug-fix-reviews/top-5-bugs-from-the-fuel-attackathon/) [S] |
| Cairo | Provable execution | [Rounding and donation logic, zkLend, about $10M](https://blocksec.com/blog/zklend-exploit-post-mortem-unraveling-the-details-and-clarifying-misunderstandings-of-the-10m-flash-loan-attack) [S] |
| Noir, Leo, Compact | Private inputs; Compact [refuses undeclared disclosure](https://docs.midnight.network/compact/explicit_disclosure) [S] | [Noir compiler bugs](https://github.com/noir-lang/noir/security/advisories); Leo [lost records and leaks](https://blog.zksecurity.xyz/posts/aleo-program-security/index.html) [S] |

**Cetus, May 2025 ($223M):** an overflow guard for a bit shift compared against the wrong limit; the shift silently cut off high bits [S: [BlockSec](https://blocksec.com/blog/cetus-incident-one-unchecked-shift-drains-223m-largest)]. $163M was [frozen by validators and partners](https://cointelegraph.com/news/dedaub-cetus-hack-post-mortem) [S]. Move kept each coin real; the price of a share was wrong [D].

General languages contribute linear capabilities ([Austral](https://borretti.me/article/how-capabilities-work-austral)), effects shown in types ([Unison](https://unison-lang.org/docs/language-reference/abilities-and-ability-handlers)), and facts inside types ([Flux](https://arxiv.org/pdf/2207.04034), [Liquid Haskell](https://ucsd-progsys.github.io/liquidhaskell/)) [S]. Roc: not verified.

**Proofs in 2026:**
- The best agent fully solved 27 of 43 Lean repositories [S: [Vero](https://rdi.berkeley.edu/blog/vero)].
- An AI-written verified Yul-to-EVM backend took about 1,700 agent-hours and $150,000, and is not production-ready [S: [Solidus](https://www.paradigm.xyz/writing/solidus)].
- Models can weaken the specification instead of solving the task [S: [MIT thesis](https://arxiv.org/pdf/2605.30914)].

So AI may write proofs; a small checker must judge them, and people must read what was proved [D].

## 3. The proposal

BHRAM Script today already has linear coins, checked 64-bit integers, no loops, no recursion and a 100,000-step budget. Users' programs cannot govern money; only four templates can. Keep that base.

| Idea | Why it earns its place |
|---|---|
| Linear coins, per asset | No copying or losing. Checked in source, again in compiled code, again by ledger totals. Flow shows one layer is not enough |
| Capabilities, no ambient authority | A contract can touch only what it is handed. No "caller", no "act as contract" |
| Signed post-conditions | "I give at most X, receive at least Y, before time T." The network rejects anything else. Short expiry blunts [Drift-style](https://thehackernews.com/2026/04/drift-loses-285-million-in-durable.html?hl=en) old approvals |
| Obligation tags | Each output discharges one named obligation, stopping double satisfaction |
| Named rounding, checked casts and shifts | `div_down` or `div_up`; no bare `/`. Targets Cetus and zkLend errors |
| Bounded loops | `for` over a list with a declared maximum; worst cost shown before signing |
| No reentrancy | Calls form a one-way graph; no callbacks |
| Carried properties | A package holds plain-language claims, formal claims and proof certificates |
| Private by default | State leaves only through `reveal`; inputs proven by STARK |
| Immutable by default | An upgrade path must be declared at birth, wait at least 7 days, and allow exit under old rules |

**Type sketch**

```
Data (copyable):  Int<bits>, Amount<A>, Key, Time, Hash, List<T, max>
Linear:           Coin<A>, Right<P>, Obligation
Facts:            {n: Amount<A> | n <= cap}
Privacy:          Secret<T>   (needs reveal)
Function:         f : (Coin<A>, Amount<A>) -> (Coin<A>, Coin<A>)
                  uses {Time}  cost <= 420
                  ensures out.0.value + out.1.value == in.0.value
```

**Execution.** A contract instance is a note: code hash, state commitment, assets. An action consumes it and creates its successor. Public actions are re-run by validators. Private ones carry a proof that this code hash was followed, plus nullifiers. Per-asset turnstiles cap damage if a proof system fails. Limits [D]: one shared note allows one update at a time, so busy markets need batching; lending needs some public state for liquidation; whoever makes the proof sees the secrets.

### Compile target

| Target | For | Against |
|---|---|---|
| **Own small IR** | Matches notes and linear values; small enough to specify and check | Own proof circuit is dangerous and costly |
| RISC-V zkVM | Rust ecosystem | Large; SP1's Lean proofs had [gaps](https://zkevm.ethereum.foundation/blog/sp1-fv) [S]; phone cost unmeasured |
| Cairo | [Lean soundness work on S-two](https://arxiv.org/pdf/2606.04311) [S]; phones proved small Cairo M programs [in about 3–10 s](https://arxiv.org/pdf/2510.14693) [S] | Different value model; dependence on another stack |
| WASM | Mature tools | Too much behaviour; no linear values or proof |
| MoveVM | Proven asset model | Account-style state; a [2026 type-confusion flaw](https://cryptodaily.co.uk/2026/07/aptos-patched-move-vm-flaw-apt-trust) [S]; no proof |

**Recommendation [O]: own small IR, "Core", with one written meaning.** First run it publicly in a small Rust interpreter. Add its STARK machine later, using the Plonky3 and BLAKE3 stack already in the private pool. Keep the proof system replaceable. No optimiser at first: Noir's advisories show why. Study [Miden](https://ethsystems.org/vendors/miden/), the closest relative (notes, local STARK proofs), including its [soundness fixes](https://raw.githubusercontent.com/0xMiden/miden-vm/main/CHANGELOG.md).

The circuit is the largest risk. Zcash Orchard carried a counterfeiting flaw for [four years](https://www.theblock.co/post/403698/zcash-vulnerability-zec-drops) until a researcher using AI found it; one [missing constraint](https://osv.dev/vulnerability/GHSA-ww9q-8r59-xv46) was enough [S].

## 4. Examples (proposed syntax; not compiled)

```
contract Escrow {
  terms buyer: Key, seller: Key, judge: Key, deadline: Time
  holds pot: Coin<BHRAM>

  action release()
    needs signed(buyer) or signed(judge)
    ensures paid(seller) == old(pot.value)
  { pay(pot, seller) }

  action refund()
    needs signed(seller) or signed(judge)
       or (signed(buyer) and after(deadline))
    ensures paid(buyer) == old(pot.value)
  { pay(pot, buyer) }
}
```

The money cannot vanish or go elsewhere. The code cannot know whether the parcel arrived, or whether the judge is honest.

```
asset Loyalty { decimals 2, cap 1_000_000.00 }

contract Issuer {
  terms shop: Key
  holds right: MintRight<Loyalty>      // exactly one exists

  action issue(n: Amount<Loyalty>, to: Key)
    needs signed(shop)
    ensures supply(Loyalty) == old(supply(Loyalty)) + n
  {
    let (coins, rest) = right.mint(n)  // refused above the cap
    pay(coins, to)
    continue { right: rest }
  }
}
```

## 5. New, borrowed, impossible

**Borrowed:** almost every part: Move, Austral, Clarity, Daml, Cardano, Simplicity, Compact, Flux, Miden.

**Possibly new [O]:** the combination: linear assets, obligation tags, signed guarantees, visible cost and proof-carrying packages on hash-based private notes. I found no system with all of them, but the search was not exhaustive, so do not claim "world's first".

**Still cannot stop:** stolen keys; a user approving a bad deal; false oracle data; bad economics; a wrong but proved specification; dishonest shops; front-running of public actions; bugs in compiler, interpreter, circuit or checker. "Verified" lean-zip still had [bugs outside its proofs](https://kirancodes.me/posts/log-who-watches-the-watchers.html) [S]. Oracles can be contained (several sources, maximum age, payout caps), not made truthful.

**Copying:** nothing prevents anyone copying open code; a licence only sets legal terms. What makes a language hard to displace is working applications, libraries, tools, teaching, proof collections, years without loss, and trust [O]. Vyper fell from [about 30% to 1% of DeFi value](https://blockworks.com/news/vyper-ethereum-smart-contract-language) [S], so good design alone is insufficient.

## 6. Tools and stages

Tools: Rust compiler; independent IR checker; formatter; test runner with attack generation; cost viewer; prover (SMT and Lean); browser playground; package registry by hash; wallet screen showing guarantees.

1. **Specify:** Core semantics, costs and 50 bad programs that must fail.
2. **Public language:** compiler, checker, interpreter, playground. Rewrite the four templates and compare results.
3. **Test network:** escrow, token, allowance, with value limits and a public break-it challenge.
4. **Properties:** automatic proofs first, Lean for hard ones. Wallets check certificates; consensus checks only the kernel rules.
5. **Private contracts:** separate circuit, two independent reviews, measured on ordinary phones.
6. **Shared markets and lending:** last.

**Fix before genesis:** program and proof version fields; code-hash identity; asset identifiers and per-asset totals; contract-note format; reserved transaction kinds (currently none for programs); obligation tags; post-condition and expiry fields; cost units and limits; exact arithmetic and time rules; upgrade rules; a way to retire a broken proof version without seizing coins. The compiler, syntax, libraries and prover can change later.

**Decision for the owner:** launch with these fields reserved and user programs off, then enable stage 3 by an announced network upgrade. Safer than launching both together [O].
