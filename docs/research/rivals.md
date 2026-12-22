# Rivals and prior art found with Grok, 22 Dec 2026 (private chat, Expert mode)
Statements by Grok unless marked CHECKED. Recheck before use.
- CHECKED: "Chronofold" is already a data structure for versioned text (arXiv 2002.09511, 2020), also a Rust crate of that name. No payment or crypto product of that name found.
- CHECKED in part: Zoi Network (zoi.network): offline Bluetooth payments, app live, offline payments planned for H2 2027 with low limits. Grok: whitepaper describes bearer notes, nearby phones as witnesses, loss of reputation or bond on a proven double spend, compensation from a reserve. Closest known rival to island note and bonded offline cash.
- StormCash (Devpost 2026): escrow locked by a bank, offline QR with chained tags, conflicting signatures as proof.
- LocalCoin (arXiv 1708.08086): nearby trusted users sign. "Ad Hoc Prevention of Double-Spending in Offline Payments" (TechRxiv 2025, 10.36227/techrxiv.174235733.38185629): spent identifiers shared by Bloom filter.
- DECaMeL (eprint 2026/3329, December 2026): first claimed post-quantum divisible offline e-cash, lattice, with code. Closest to the self-naming note. Also Deo and others 2020/614; Chaum-Fiat-Naor; compact e-cash 2005/060.
- Unicity (arXiv 2606.02181, 2608.05316): self-contained tokens passed off chain, sharded uniqueness layer, proof layer reported live since September 2026. Closest to the online idea.
- Carbon (arXiv 2209.09580): payments by reliable broadcast, about 1M tx/s claimed. monoCash (TDSC 2024): trusted monotonic counters.
- Crunchfish; Mastercard multi-hop patent WO 2023/114035.

## Finality without committees (Grok, second private chat, 22 Dec 2026, 04:55; statements by Grok, recheck)
- Consensus number of single-owner asset transfer is 1 (Guerraoui and others, arXiv 1906.05574): payments need no consensus.
- RAI, "Validator Changes and Equivocation Tolerance for Payments", eprint 2026/3288: payments by certificates that stay valid across validator changes, forks resolved within a few epochs, no full pause. To be read first.
- FastPay arXiv 2003.11506; failures in practice: owner equivocation locks the coin, epoch changes, Sui stalls in May 2026.
- Handel arXiv 1906.05132: 4,000 BLS signatures aggregated in under 900 ms over 2,000 AWS instances, 56 KB per node (not quantum-safe). STARK aggregation of hash-based signatures: eprint 2021/1048, 100 to 200 KB for thousands.
- No published measurement for millions of members in one certificate found.
- Suggested unexplored combination: single-owner certificates + aggregation of hash or lattice signatures by all members + RAI-like handover. Main argument against: membership changes, equivocation and signature size together, no composed proof.
