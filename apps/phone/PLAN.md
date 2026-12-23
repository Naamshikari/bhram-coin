# Phone apps

One wallet in Rust (`crates/bhram-wallet`), one library around it for both phones (`core/`), and two thin native apps: Android in Kotlin with Compose (`android/`), iPhone in Swift with SwiftUI (`ios/`). No rule about money is written a second time.

## What has run, and where
| Part | Has run | Has never run |
|---|---|---|
| `core/`: wallet, private money, offline hand-over, codes, vaults, contracts, drawings | on 23 Dec: 25 unit tests, 9 through Python, the last one on the real ledger | on a phone |
| Kotlin app logic (`android/logic`) | on 23 Dec: 3 tests, one on the real ledger, two phones by a bad radio | on a phone |
| Android app: screens | type-checked against the core and stand-ins for Compose; not compiled by Android's tools | everything |
| Android app: Keystore, carriers | nothing: only its grammar was checked | everything |
| iPhone app: screens, enclave, carriers | nothing: only its grammar and the names it calls in the core were checked | everything |
| NFC, Bluetooth, Wi-Fi, camera, distance, chip evidence | nothing | everything, on any device |

Google's and Apple's tools cannot be installed where this was written. The steps are in BUILD.md. `.github/workflows/phone.yml` builds and tests both; it starts by hand or with a version tag. Nobody should be told that the apps work before that workflow is green and two real phones have paid each other.

## Shape
- `core/src/wallet.rs`: the wallet's calls, the rule for the code (10 digits or words with letters).
- `core/src/talk.rs`: one offline payment. It brings the wallet's own messages across, over all radios at once.
- `core/src/codes.rs`: QR codes, also moving ones for things too long for one picture.
- `core/src/chip.rs`: chip signatures and the makers' evidence, in the form the network checks.
- `core/src/view.rs`: every line the screens show.
- `core/src/live.rs`: a payment on its way. A node of one's own tells every step and vote; a public one tells only the end, and then only that is drawn. Whether it is final, the wallet proves for itself.
- `core/src/vaults.rs`, `contracts.rs`, `net.rs`: the vault and signing on two devices, contracts and assets, what the node says about the network.
- `core/src/art.rs`: the desktop's emblems, medals, seals and notes as plain lines. Both apps only draw them.
- Tabs: Core, Shielded, Offline, More. Under More, as on the desktop: Send, Receive, Ledger, Zones, Limits, Vault, Contracts, Staking, Nodes, Settings.
- The apps supply storage, a connection to a node, radios, a chip key and screens. Wallet calls never run on the screen's thread.
- `network.json`: which network both apps belong to. Without a genesis hash the person joins a network with an invitation at the first start (`core/src/join.rs`).

## Storage
| | Android | iPhone |
|---|---|---|
| Records | AES-GCM with a file key | the same |
| File key is locked by | AES key in the Keystore, StrongBox if there | P-256 key in the Secure Enclave (ECIES) |
| Opens after | finger, face or screen lock, each time | Face ID, Touch ID or passcode, each time |
| Copies | `allowBackup=false`, `noBackupFilesDir` | `ThisDeviceOnly`, left out of backups |
| No screen lock | the app says so; the file key is then not bound to the owner | the same |

The code is a second lock inside the wallet file: Argon2id with 64 MiB, and after three wrong codes a wait of 5 s that doubles up to an hour and survives a restart. If the screen lock is removed, the chip destroys the key: the coins come back with the 24 words, offline cash on that phone does not.

Several wallets can be on one phone. The present one lies in the folder `now`, each other in a folder `aside-<time>` with its address beside it, readable; its offline cash and its chip key go with it. If the chip has lost the file key, bringing a wallet back moves the unreadable files to `lost-<time>`.

## Chip keys
- The 24-word keys cannot live in a chip: it only knows keys it made itself. The chip key signs hand-overs of offline cash together with the phone's own key.
- iPhone: ML-DSA-65 from iOS 26, P-256 before. Evidence: App Attest over the enclave key.
- Android: P-256 with key attestation. P-256 does not withstand quantum computers.
- The network takes chip evidence only for the phone families named in its genesis settings. If it refuses, the app registers the phone without: up to 25 per note, bond five times, 30 minutes.
- A chip stops copying the key. It does not stop a changed app from signing the same note twice.

## Ways across
| Carrier | Android | iPhone | Android with iPhone |
|---|---|---|---|
| QR, both cameras | yes | yes | yes |
| Bluetooth LE channel | yes | yes | yes |
| Wi-Fi, same network or hotspot | yes | yes | yes |
| Wi-Fi without a network | Wi-Fi Aware | Apple's own | no |
| NFC | card and reader | reader only, started by a button | when the iPhone pays |

No carrier is needed for certain. Each takes packets of at least 240 bytes and may lose them. This is for speed and against loss, not for secrecy. UWB carries no data: neither system gives apps a way to do that.

## A second phone with the same note
Once a note is offered, the receiver's phone puts a 48-byte question where every phone near can read it over Bluetooth LE. An open wallet reads it (`Ear`); the core says whether it holds that note, and if so the phone answers with a signature by the note's giver. The receiver then sees "Another phone near you holds the same note" and can only refuse. The giver's own phone stays silent. The question tells nothing to anyone who does not know the note.

## Distance
- Android 16 with UWB: provisioned STS with the session's own key, double-sided.
- iPhone: tokens inside the encrypted session. Apple does not say whether the measurement is double-sided, so the app reports "no" and the screen always says "not checked".
- Android and iPhone cannot measure each other.

## Known gaps
- A second phone with the same note is found only over Bluetooth, only while its wallet is open, and only if its app is unchanged. A finding is a warning; silence proves nothing. The carrying over Bluetooth has never run.
- Notices while the app is closed work without any push server, so the systems decide how well. Android runs a job about every half hour, later when the phone sleeps, never after a forced stop. iOS wakes the app when it likes, often a few times a day, never after it was swiped away. Dates known beforehand (offline cash, islands) come on time on both. Private payments cannot be noticed while the wallet is locked. Not with Tor: no look in the background, only dates.
- Zones: the page explains them; no wallet or node call exists yet on any platform.
- A phone pays and is paid on an island. It cannot be a keeper or open one: no counter that a restore leaves alone.
- A phone can stake, but earns nothing without a node of the same wallet on a computer.
- Tor is inside the apps (`core/src/route.rs`, `bhram-privnet`), for onion addresses only. It has never run on a phone. Nym is not: its libraries and the private pool's cannot be in one program.
- Not on a phone by nature: a node of one's own, a validator, a keeper's seat. Each page says why. A bond can be ended from the phone.
- Automatic locking ends at one hour. The desktop's "Never" is left out: a phone is lost more easily.
- Neither app looks for updates by itself.
- Not in the apps yet: the vote, neighbour phones and self-naming notes. They follow when the ledger and the shared wallet have them.
- English only.

## Tests
- `core/check.sh`: the library driven from Python. With `BHRAM_DEVNET` also private payments and an offline hand-over on the real ledger.
- `android/check-logic.sh`: the Kotlin logic without Gradle.
- `ios/Tests`, `android/app/src/androidTest`: storage and the first screens, in the workflow.

## First test on real phones
1. Two phones without screen lock warnings: create, back up, restore.
2. A payment with internet both ways, then a private one: how long the proof takes and whether 64 MiB for unlocking is there.
3. Offline by QR alone, then each radio alone (switch the others off), then Android with iPhone.
4. Remove the screen lock and look at what the app says.
