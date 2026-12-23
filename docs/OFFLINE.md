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
- Total live offline value per wallet is capped by its free bond. Payout order: harmed receivers, then the insurance pool within its cap, then burn. Total payout never exceeds note + bond - penalty. The penalty is one note (until 22 Dec 2026: 2 with a chip, 4 without); the rest of the bond is for the harmed.
- Harmed receivers are paid when the time to claim the note is over (30 h after issue with a chip, 24.5 h without), and not sooner than 6 h after the proof. So everybody who claims in time is counted before anybody is paid.
- With `b` the bond in notes and `n` claims: up to `b` claims are paid in full, beyond that each gets one part of `n - b + 1` (`Params::share`).

## Known limits, to be shown in the app
With k copies the cheat gains k notes and loses note + bond. He can also put names of his own among the harmed, and nobody can tell them from real people. The payout rule is made so that this never turns a loss into a gain. Gain of one note at its limit, in BHRAM, with 30 own names (by formula; `tests/gain.rs` runs the rules):

| Real victims | Chip, before | Chip, now | No chip, before | No chip, now |
|---|---|---|---|---|
| 2 | -12.5 | -100.0 | -53.1 | -73.2 |
| 3 | **+81.8** | -3.2 | -29.5 | -49.1 |
| 4 | +176.5 | **+93.8** | -5.9 | -25.0 |
| 5 | +271.4 | +190.9 | **+17.9** | -0.8 |
| 6 | +366.7 | +288.2 | +41.7 | **+23.4** |

**What no payout rule can stop:** from `b + 1` real victims on (4 with a chip, 6 without) the goods alone are worth all he put up. Only fewer copies or a larger bond help there: the chip, the flags, the 7 days, the small limit and the short life. The simulator prints the table for k = 1 to 1000.

**A friend who claims first.** An undisputed claim is paid after 6 h. If a friend of the cheat claims at once and all victims stay offline longer than that, the limit is one victim lower: with own names it pays from 3 (chip) and 5 (no chip), at most one note. If every first claim waited for the end of the claim time, this would be closed. The price: honest receivers wait up to 30 h instead of 6 h. For the owner to decide.

**Victims who stay offline too long.** Whoever does not claim within 24 h after the end of the note's life gets nothing, and value and bond go back to the issuer. A cheat who pays people just before they go somewhere without internet for longer has goods for nothing, for every note, without any proof in time. The app must say until when the receiver has to be online. A longer claim time would help and would lock honest bonds as much longer. For the owner to decide.

## Under the emergency lock (docs/KEYS.md)
Signatures may be forged then. A hop also shows a rung of the issuer's ladder: a secret under a hash that only the issuer and whoever he paid know. So a received note can still be shown until its normal claim time is over, by anybody, without a signature that counts and without a fee (`Redeem` without a claim). Its receiver is paid; if the phone is registered, to its wallet, where the backup key spends it.
- Nobody shows it in time: value and bond go back to the offline account, as always. From there anybody can send the whole deposit home, unsigned: to the owner's own address and nowhere else, less the smallest fee.
- Two receivers are shown: no sentence, because signatures prove nothing then. But the issuer gets nothing back. A claim from before the lock is paid; the rest of the value and the bond stay in the note (`doubt`) until the release that ends the lock decides.
- What remains: somebody who breaks both signature schemes **and** has seen a rung (on the radio or on chain) can bring a note into doubt. He gains nothing by it.
Until 22 Dec 2026 no claim was taken under the lock and everything went back to the issuer, so he kept goods and money. The app still has to tell people to claim before a lock: the wallet has no way to send anything under the lock yet.

## State, 22 Dec 2026
The payout rule and the claims under the lock are written, not compiled and not run (branch offline2). Before them 54 tests passed in crates/bhram-offline (nodes 346de0e with ledger 8513a16). The ones that carry the promises: `tests/ledger.rs` (note, copy, wallet recovery and emergency lock on the real ledger with real signatures), `module.rs` (copy paid from the bond, flag for good, half-life, bounded payouts), `phone.rs` (one signature per note through crashes, freshness, one hop), `properties.rs` (money conserved for random runs, no payout over the bound), `transfer.rs` (payment over five bad channels, simulated), `attest.rs` (a real App Attest object; Android chains are made up).
Not done here: real phones and radios, a real Android attestation, the chip tier is off until the genesis file names an app. The simulator (`offline-sim`) prints the table for k = 1 to 1000.
