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
- **iPhone:** a Secure Enclave key whose public part goes into the App Attest
  `clientDataHash` (`attest::apple::client_data`). From iOS 26 it may be
  ML-DSA-65 (pure ML-DSA, empty context), which is built to withstand quantum
  computers; older iPhones use P-256.
- **Android:** a KeyMint P-256 key with its attestation. Android 17 has
  ML-DSA-65 in Keystore, but we have no confirmation of which phones attest it,
  so it is not used yet. P-256 does not withstand quantum computers.
- P-256 signatures go to Rust as r and s, not DER (`ChipSig`).
- The chip tier (up to 100, bond three times) is switched on by the genesis
  settings, one phone family at a time, and is off by default. Without accepted
  evidence the phone is registered without evidence: up to 25 per note, bond
  five times. Build and test for that limit first.
- The phone key and the journal stay out of every backup. A restored old
  journal would forget which notes were already given away.
- A chip key stops copying the key. It does not stop a changed app from
  signing the same note twice, so the signing counter and the "already given
  away" mark must also sit behind it. What cannot be put there is a known limit.
- Offline payment is refused if the last sync is more than 24 hours old or the
  clock is more than 2 minutes off.
- **One hop.** A received note cannot be passed on without internet. The screen
  says "Go online to use it", not that something failed.
- **How long a note lives.** With a chip: full limit for 1 hour, then a
  half-life curve to exactly zero at 6 hours. Without a chip: 30 minutes. The
  app asks `Params::age_limit` and never calculates it.
- That falling limit and the 7 days before a new wallet can issue
  come from the Rust crate `bhram-offline`, never from the app. So do the only
  three status words: `Bonded`, `Settling`, `Final`.
- Time and random bytes are passed in by the app. Random bytes come only from
  the system generator.

### What the screens may say
- The check for a second phone nearby, and the check between your own phones,
  are warnings. If they find nothing, the screen says "No warning. A copy is
  still possible." It never says "no copy".
- Both screens show the number from `Session::words()`, and both people compare
  it before paying.
- An NFC tap or a Bluetooth link does not prove the other phone is near: both
  can be relayed. Only UWB ranging measures distance (next part).

### Distance
The app fills `proximity::Ranging` from its **own** radio, never from what the
other phone says, and shows only what `proximity::judge` answers:

| Answer | Screen |
|---|---|
| `Near` | near |
| `Far` | far away: a warning |
| `NotChecked`, also when there is no UWB | "Distance not checked" |

- At least 16 samples within 15 seconds. All of them are handed over, also the
  ones that look wrong.
- Android 14 and later: provisioned STS with `Session::uwb_key()` (16 bytes),
  double-sided ranging.
- iPhone: an app cannot set the key. The discovery token goes to the other phone
  as `Message::RangingToken`, inside the encrypted session.
- Open: whether iPhone ranging between two phones is double-sided is not
  confirmed. Until Apple says so, report `double_sided = false`. The answer is
  then always "Distance not checked" on iPhones.
- `Near` means a device holding this session's key is close. It does not say
  which person holds it, and nothing about copies.

## Transfer bundle
One transfer, several carriers at once; the copy check is part of the transfer.
The app writes one `frames::Channel` for each carrier (packets of at least 240
bytes, send, receive). One `frames::Sender` feeds them all.

| Carrier | Job | Android | iPhone |
|---|---|---|---|
| NFC | tap: exchange keys and a one-time number | reader and card mode | card mode only with Apple's permission in some regions; else reader |
| Bluetooth LE | carry data, find a second phone offering the same note | yes | yes, to Android too |
| Wi-Fi | carry the large signatures fast | Wi-Fi Aware or Direct | Apple's peer Wi-Fi reaches Apple devices; to Android use Wi-Fi Aware where offered |
| UWB | measure the distance; may also carry data | some phones | iPhone 11 and later, not every model |
| QR | works on every phone, also as the only carrier | yes | yes |

The bundle is spread over all carriers, and any large enough mix of packets
rebuilds it, so a carrier that is missing or drops out does not stop the
transfer. No carrier is required (decided). This is for speed and safety against loss, not secrecy: one carrier
alone can be enough. QR alone must always work. ML-DSA signatures are
about 3.3 KB each or more, so QR needs moving frames. Which pairs of phones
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
