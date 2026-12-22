# Phone app: plan

**There is no phone app yet.** This folder holds this plan and a proof
(`proof/`) that the wallet in Rust can be called from Kotlin and Swift.
Nobody should be told that an Android or iPhone app exists.

## Until then
The web wallet can be added to the home screen of a phone. It uses the same
Rust wallet. It works on 360 px screens and opens without a network.
It cannot do what an app can: keep its file behind the phone's
security chip, prove that its own code was not changed by the site that
sends it, work in the background, hide the internet address through Tor or Nym, or pay
without internet. It is for small amounts.

## Shape of the app
- One wallet: `crates/bhram-wallet`. UniFFI generates Kotlin and Swift from
  one thin Rust file. No rule about money is written a second time.
- Android: Kotlin with Compose. iPhone: Swift with SwiftUI. Two thin native
  screens instead of one shared JavaScript layer, so that keys never pass
  through a JavaScript engine.
- The app supplies three things: storage, a connection to a node, the
  screens. Wallet calls run away from the screen thread.
- The phone checks certified blocks itself, like the web and desktop wallet.
  It is not a validator and earns nothing by itself.

## Storage
The wallet file is already encrypted by the passcode (below). The app
encrypts it once more with a key the phone's chip holds:

| | Android | iPhone |
|---|---|---|
| Key | Keystore, StrongBox if present | Keychain, Secure Enclave key |
| Opens only | after fingerprint, face or screen lock (`setUserAuthenticationRequired`) | same (`.userPresence`) |
| Copies | not in cloud backup (`allowBackup=false`) | `WhenPasscodeSetThisDeviceOnly` |
| Phone has no screen lock | the app says so and does not claim this protection | same |

If the check is not available or fails, the answer is "no". The old app
answered "yes" when the phone had no fingerprint reader.

## Passcode
The old app used 6 digits, 50,000 rounds of plain SHA-256 and no limit on
attempts. A copied file could be opened by trying all million codes.

| | Old | Now, shown by the proof |
|---|---|---|
| Stretching | SHA-256, 50,000 rounds | Argon2id, 64 MiB, 3 rounds |
| Shortest code | 6 digits | 10 digits, or 8 characters with letters; simple rows refused |
| Wrong codes | no limit | after 3: wait 5 s, doubling up to 1 hour |
| App restarted | starts again | the wait continues; each try is counted before it is made |

What the app must say in plain words: the passcode protects this phone's copy
if the phone is lost. It does not replace the 24 words, nobody can reset it,
and it does not help against someone who sees you type it or a phone that is
already taken over. The waiting time stops people who try codes in the app;
against someone who copied the file, only the length of the code and the
phone's chip help.

## Chip keys and offline cash
Rules: `docs/OFFLINE.md`. The phone is where they matter most.

- The 24-word keys cannot live in the chip: a chip makes its own keys and never
  gives them out, so they could not be restored from words. They stay in the
  encrypted wallet file. Offline notes get a **separate key made in the chip**,
  bound to the wallet by its bond on chain. A lost phone means that key is
  gone; the bond returns through the wallet after its waiting time.
- iPhone: ML-DSA-65 in the Secure Enclave from iOS 26
  (`SecureEnclave.MLDSA65`). Android: ML-DSA-65 in Keystore, in secure
  hardware, from Android 17. The chip limit (up to 100, bond three times)
  applies only with a valid attestation; every other phone uses the lower limit
  (bond five times).
- Open question to settle on real phones first: Google does not say whether
  Android 17 attests ML-DSA keys, and says so only for later steps. On iPhone
  the key itself has no public attestation; App Attest vouches for the app.
  If attestation is missing, the phone counts as "no chip".
- A chip key stops copying the key. It does not stop a changed app from
  signing the same note twice, so the signing counter and the "already given
  away" mark must also sit behind it. What cannot be put there is a known limit.
- Freshness (24 hours), falling note value (6 hours), 7 days before a new
  wallet can issue, and the `Bonded` / `Settling` / `Final` words come from the
  Rust crate `bhram-offline`, never from the app.

## Transfer bundle
One transfer, several radios at once; the copy check is part of the transfer.

| Carrier | Job | Android | iPhone |
|---|---|---|---|
| NFC | tap: exchange keys and a one-time number | reader and card mode | card mode only with Apple's permission in some regions; else reader |
| Bluetooth LE | carry data, find a second phone offering the same note | yes | yes, to Android too |
| Wi-Fi | carry the large signatures fast | Wi-Fi Aware or Direct | Apple's peer Wi-Fi reaches Apple devices; to Android use Wi-Fi Aware where offered |
| UWB | prove the phones are really close | some phones | iPhone 11 and later, not every model |
| QR | works on every phone, also as the only carrier | yes | yes |

The data is split so that no single carrier has all of it, and both phones sign
a summary of everything received on every carrier. A phone without a carrier
says so and uses the rest; QR alone must always work. ML-DSA signatures are
about 3.3 KB each, so QR needs several moving frames. Which pairs of phones
really work together is unknown until tested.

## Private payments, budgets, routes
Same screens as the web wallet. Private proofs are made on the phone; how long
that takes and how much memory it needs has not been measured. Stem routing by
default, Tor or Nym if chosen, from the Rust crate `bhram-privnet`.

## Order of work
1. Android app: create, restore, unlock, receive, send with the four states,
   history. Test on real phones, including one with little memory (64 MiB is
   needed to unlock).
2. The same on iPhone. Needs a Mac and an Apple developer account.
3. Scanning QR codes, notifications for final payments.
4. Offline cash, first by QR between two Android phones, then the other carriers.
5. An outside check of storage and passcode handling before any coin has value.

## Proof
`proof/check.sh` builds the library, runs `tests/proof.py` through generated
Python bindings (create, restart, unlock, 24 words, restore, delay across
restarts, weak codes, storage and network failures) and writes the Kotlin and
Swift bindings. It does not compile Kotlin or Swift, does not build for ARM,
and has never run on a phone.
