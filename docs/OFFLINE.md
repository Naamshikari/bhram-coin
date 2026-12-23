# Offline cash (owner's design, 20 and 22 Dec 2026)

Principle: a copy cannot be made impossible, so it must cost more than it gains. Never claim more than that. Status words: `Bonded` offline, `Settling` after one side is online, `Final` after settlement. An offline note is linkable and is never called private.

## The owner's ten points (all are requirements)
1. Proven copy: the issuer's bond is cut at once, the wallet is flagged for good, everyone learns it, online or offline. Proof means two valid signatures over the same note to two different receivers. A failed payment alone is never proof, so nobody can be framed.
2. Online payments wait 1 to 2 seconds before Final so that a double spend has time to surface. This is the block time and vote round.
3. Freshness: a receiver who has not synced within 24 hours must go online before accepting an offline note.
4. Nearby duplicate: if a second phone close by offers the same note, the receiver's app warns.
5. The thief's own phones: when two devices of one wallet sync, a copy leaves a record and the first phone itself warns on the transaction.
6. Moving number: a note's number moves with time from a value the chain knows in advance; a copy with a wrong number is recognised.
7. Closed area: flags travel phone to phone while offline. The first person to come online opens the copy.
8. 10% of fees go to the insurance pool; a new wallet waits 7 days before it can issue offline; a copier is never forgiven on that identity.
9. Transfer bundle: NFC, Wi-Fi, Bluetooth, UWB and QR together, data split across them, the copy check bound inside the transfer.
10. Place: small limits, for where there is no internet. A shop with internet stays online.

## Parameters
- Phone key in a security chip with valid attestation: up to 100 BHRAM per note, bond 3 times the note.
- No chip (computer, older phone): up to 25 BHRAM per note, bond 5 times the note. (25 is a proposal.)
- Note age: with a chip, full limit for 1 hour, then a half-life curve to exactly zero at 6 hours. Without a chip the note lives 30 minutes. Settlement after the first redeem: 6 hours.
- Total live offline value per wallet is capped by its free bond. Payout order: harmed receivers, then the insurance pool within its cap, then burn. Total payout never exceeds note + bond - penalty.

## Known limits, to be shown in the app
With k copies the cheat gains k notes and loses note + bond. If he never asks for compensation he breaks even at k = 4 with a chip and k = 6 without. **But he can put names of his own among the harmed and get part of his bond back: then copying pays from 3 real victims with a chip and from 5 without** (`tests/gain.rs`, real rules; found by the worker of beyond-offline). Beyond that only the chip, the flags, the 7 days, the small limit and the 6 hours hold it back. The simulator must print this table for k = 1 to 1000 and find the cheapest attack.

## Under the emergency lock (docs/KEYS.md)
Hops are signed with keys that may be forged by then, so from the lock on the ledger takes no claim, no proof of a copy and no new note. What was claimed before is still paid. An unclaimed note runs out as always and its value goes back to the offline account it was made from. From there anybody can send the whole deposit home, unsigned: to the owner's own address and nowhere else, less the smallest fee. The owner's backup key spends it there, so nothing waits for a new release. **So whoever holds offline money that was not claimed before the lock loses it.** A lock by vote is known at least 24 hours before; a lock by canaries comes without notice. The app must tell people to go online and claim as soon as a vote for a lock is seen.

## State, 22 Dec 2026 (nodes 346de0e with ledger 8513a16)
54 tests pass in crates/bhram-offline. The ones that carry the promises: `tests/ledger.rs` (note, copy, wallet recovery and emergency lock on the real ledger with real signatures), `module.rs` (copy paid from the bond, flag for good, half-life, bounded payouts), `phone.rs` (one signature per note through crashes, freshness, one hop), `properties.rs` (money conserved for random runs, no payout over the bound), `transfer.rs` (payment over five bad channels, simulated), `attest.rs` (a real App Attest object; Android chains are made up).
Not done here: real phones and radios, a real Android attestation, the chip tier is off until the genesis file names an app. The simulator (`offline-sim`) prints the table for k = 1 to 1000.
