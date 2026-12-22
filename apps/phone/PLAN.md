# Phone app: plan

**There is no phone app yet.** This folder holds this plan and a proof
(`proof/`) that the wallet in Rust can be called from Kotlin and Swift.
Nobody should be told that an Android or iPhone app exists.

## Until then
The web wallet can be added to the home screen of a phone. It uses the same
Rust wallet. It works on 360 px screens and opens without a network.
It cannot do three things an app can: keep its file behind the phone's
security chip, prove that its own code was not changed by the site that
sends it, or work in the background. It is for small amounts.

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

## Order of work
1. Android app: create, restore, unlock, receive, send with the four states,
   history. Test on real phones, including one with little memory (64 MiB is
   needed to unlock).
2. The same on iPhone. Needs a Mac and an Apple developer account.
3. Scanning QR codes, notifications for final payments.
4. An outside check of storage and passcode handling before any coin has value.

## Proof
`proof/check.sh` builds the library, runs `tests/proof.py` through generated
Python bindings (create, restart, unlock, 24 words, restore, delay across
restarts, weak codes, storage and network failures) and writes the Kotlin and
Swift bindings. It does not compile Kotlin or Swift, does not build for ARM,
and has never run on a phone.
