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
- Total live offline value per wallet is capped by its free bond. Payout order: harmed receivers, then the insurance pool within its cap, then burn. Total payout never exceeds note + bond - penalty. The penalty is one note (the owner, 23 Dec 2026; before 2 with a chip, 4 without); the rest of the bond is for the harmed.
- Harmed receivers are paid when the time to claim the note is over (78 h after issue with a chip, 72.5 h without), and not sooner than 6 h after the proof. So everybody who claims in time is counted before anybody is paid.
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

**A friend who claims first.** An undisputed claim is paid after 6 h. If a friend of the cheat claims at once and all victims stay offline longer than that, the limit is one victim lower: with own names it pays from 3 (chip) and 5 (no chip), at most one note. If every first claim waited for the end of the claim time, this would be closed. The price: honest receivers wait up to 78 h instead of 6 h. For the owner to decide.

**Victims who stay offline too long.** Whoever does not claim within **three days** after the end of the note's life gets nothing, and value and bond go back to the issuer. The owner chose three days on 23 Dec 2026 instead of 24 hours, because a cheat who pays people just before they go somewhere without internet had goods for nothing. The price: an honest bond is locked 84 h with a chip and 78.5 h without (before 36 and 30.5), and the harmed of a copied note are paid that much later. An undisputed claim is still paid after 6 h. Whoever stays away longer than three days still loses.

## A note "instead" of an online payment
A payment can go to the network through a neighbour's phone (NEIGHBOUR.md). If no answer comes back, it may be final or not. A note given then says: *only if that payment does not come true*. It names the payment's id, its last epoch and the notes it spends; that is part of what the giver signs. The receiver takes it only if it names the slip he holds himself.
- **Shown and claimed like any note**, within the normal three days. Nothing has to be proved by the receiver: when the claim would be paid, the ledger asks the records of the vote (`Records::fate`).
- **The payment is booked:** the claim is void for ever; value and bond go back to the giver.
- **It can never become final** (a note went to a rival; or was freed after the week; or the record of the last epoch is made and names it nowhere): the claim is paid.
- **Undecided:** value and bond stay and the ledger asks again every hour. *No clock of the note ends this wait.*
- To give one phone two notes with different conditions, or one without, is a copy. Otherwise a giver could name a payment that came true long ago.
- Of a copied note only the claim that waits is held back, with its share; the others are paid.

**The times.** A slip through a neighbour lives six epochs, one hour; the vote knows about 70 minutes later at most, long before the 6 h of a claim. If a member has echoed the slip and nobody shows a count, it is *held*: from the record two epochs later at least seven days and 900 records. Then the claim is decided about 7 days and 8 hours after the note was made, if the records come in time. The normal end of a note (78 or 84 h) is far shorter, so its times do not fit; that is why the ledger waits for the decision and not for a time. An honest giver whose slip got stuck has his bond locked for that week.
**A payment nobody knows.** The records answer from 1,008 records (a week) before the last epoch until 1,008 after it; for a note that still has a mark, also later.
- *When a note is shown:* if the records cannot answer, it is not taken. Too far back means that they never will; too far ahead, that the receiver may come again.
- *If a claim that was taken gets there*, it ends: value and bond go to the insurance within its cap and the rest is burned. So no claim stays for ever, and two people cannot fill the ledger with questions nobody can answer.
- *Why nobody gets the money:* the payment may have come true or not. To pay the receiver could pay him twice; to pay the giver could give him his goods for nothing. Either way a pair could plan for it. When both lose, no pair gains.
- *Why no honest person loses it:* a slip lives an hour and a note is shown within three days, so the records know the payment then and for days after. From there the ledger asks every hour. A payment named nowhere is dead at once, with the record of its last epoch. One that is held stays known while it is held, and each of its notes is freed after its own week; that mark, too, is remembered for days. The question would have to fail for days on end while records go on. If the chain stands still, the records do too, and nothing is forgotten.

**State:** the ledger of this branch has no votes yet and refuses such notes. On the base of `votenode` one function has to be connected (`fate` in `ledger.rs`). At most 16 notes may be spent by the named payment.
**Island and self-naming notes** do not have this rule, so an app must not give one for a payment whose slip is signed. They do not need it: the bonded note is enough as a way out, and to name a payment's notes in a self-naming note would link it.

## Under the emergency lock (docs/KEYS.md)
Approved by the owner on 23 Dec 2026 for all three notes.
Signatures may be forged then. A hop also shows a rung of the issuer's ladder: a secret under a hash that only the issuer and whoever he paid know. So a received note can still be shown until its normal claim time is over, by anybody, without a signature that counts and without a fee (`Redeem` without a claim). Its receiver is paid; if the phone is registered, to its wallet, where the backup key spends it.
- Nobody shows it in time: value and bond go back to the offline account, as always. From there anybody can send the whole deposit home, unsigned: to the owner's own address and nowhere else, less the smallest fee.
- Two receivers are shown: no sentence, because signatures prove nothing then. But the issuer gets nothing back. A claim from before the lock is paid; the rest of the value and the bond stay in the note (`doubt`) until the release that ends the lock decides.
- What remains: somebody who breaks both signature schemes **and** has seen a rung (on the radio or on chain) can bring a note into doubt. He gains nothing by it.
Until 22 Dec 2026 no claim was taken under the lock and everything went back to the issuer, so he kept goods and money. The app still has to tell people to claim before a lock: the wallet has no way to send anything under the lock yet.

## State, 22 Dec 2026
With the new payout rule and the claims under the lock all 64 tests of crates/bhram-offline pass (22 Dec, release build on Windows, commit 89bba9e). The ones that carry the promises: `tests/ledger.rs` (note, copy, wallet recovery and emergency lock on the real ledger with real signatures), `module.rs` (copy paid from the bond, flag for good, half-life, bounded payouts), `phone.rs` (one signature per note through crashes, freshness, one hop), `properties.rs` (money conserved for random runs, no payout over the bound), `transfer.rs` (payment over five bad channels, simulated), `attest.rs` (a real App Attest object; Android chains are made up).
Not done here: real phones and radios, a real Android attestation, the chip tier is off until the genesis file names an app. The simulator (`offline-sim`) prints the table for k = 1 to 1000.
