# Chronofold: the technology; BHRAM: the coin

Names chosen by the owner, 22 Dec 2026. BHRAM = Bearer Hash-proven Recursive Autonomous Matter. Trademark not checked.
Idea: money behaves like matter, not like a data entry. Each note folds its own past into one proof and carries it; the network records only that a note was spent.

Three laws, each a tested rule
1. Nothing comes from nothing: supply cap 369,000,000 and the supply equation on every block.
2. One thing is not in two places: one spend per note; a proven copy costs the bond and a permanent flag.
3. Time goes one way: a final payment is not reversed.

Science-based parts, all chosen by the owner
- Light-speed check (offline): UWB secure ranging bounds the distance of the other phone. Missing UWB is shown as "distance not checked", never as near.
- Quantum input to the daily witness lottery: the public CURBy beacon (NIST and University of Colorado, daily) is mixed in. It must only add randomness: the internal beacon alone must stay secure, a missing or late value must not stop the draw, and whoever submits the value must not gain a choice.
  Status 22 Dec: CURBy's quantum output could not be confirmed live (last copy seen is dated 22 Aug 2025). The slot is built, the source is off, and nothing may claim quantum randomness is in use until a live source is proven.
- Half-life limit: the offline limit falls exponentially with age and is exactly zero at 6 hours. Integer arithmetic only.
- Adaptive network: links that deliver well are strengthened, poor ones dropped, with random exploration and address-group diversity kept so an attacker with fast nodes cannot surround a victim.
- Compression of proofs is part of the first release (bhram-fold). A versioned slot is kept for lattice folding and for quantum money.

Words we may use: "built to withstand quantum computers", "try to break it". Never "unhackable", "no competitor" or "first in the world" without evidence.

Added by the owner, 22 Dec (basis: docs/research/nature.md)
- Invention A, self-naming note (crate bhram-selfname): private offline note; two openings reveal the cheat's secret, one reveals nothing. Replaces "offline notes are linkable" when it passes its own kill tests; until then the bonded linkable note stays.
- Invention B, island note (crate bhram-island): 7 registered keepers, 5 signatures, no internet; falls back to A.
- No-chip offline notes live 30 minutes; chip notes 6 hours. Bond multiples unchanged (5 and 3).
- Dormant safe: 24 h wait, cancel key, fixed recovery address (a BHRAM Script standard contract).
- Two independent proof verifiers must both accept; disagreement stops only the private pool. The second is written from the specification without seeing the first.
- Cycle clearing: debts that form a loop cancel without moving money, with every party's signature.
- drand as the external input of the daily draw while no quantum source is live. It is classical, not quantum-safe; the internal beacon must stay sufficient alone.
Patents on offline payment exist (Crunchfish, Mastercard): legal check before any public release. No "first in the world" claim before Unicity, DECaMeL and Briolette are read.
