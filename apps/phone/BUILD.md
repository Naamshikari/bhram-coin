# Building the phone apps

Both are built on GitHub's machines. Nothing has to be installed on the owner's PC or Mac for that.

## On GitHub
1. Push the state to build to one of three branches. Nothing else starts it:
   - `git push origin phones2:build-android` builds the Android app
   - `git push origin phones2:build-iphone` builds the iPhone app, unsigned
   - `git push origin phones2:build-phones` does both and also tries Android on an emulator
2. Watch it under Actions, "Phone apps", or with `gh run watch`. Once the workflow is on the default branch it can also be started there by hand.
3. When a run is green, take the files from the bottom of its page, or with `gh run download`:

| Package | Holds |
|---|---|
| `bhram-android-debug` | `app-debug.apk`, for any phone from Android 12 |
| `bhram-iphone` | `BHRAM-unsigned.ipa` for a real iPhone from iOS 17, `BHRAM-simulator.zip`, the test report |

A private repository pays for a Mac runner with ten included minutes per minute. One iPhone run takes up to 90 minutes at worst, so do not start it for every small change. Its first step only checks the types of all Swift files; a fault there ends the run after minutes. On a Mac with Xcode the same is `cd apps/phone/ios && ./make.sh types`.

## Android: put it on the phone
Copy `app-debug.apk` to the phone and open it; allow "install unknown apps" for the app that opens it. Or with a cable and USB debugging: `adb install app-debug.apk`.

## iPhone: put it on the phone
An iPhone runs nothing unsigned. Two ways:
- Without the paid Apple programme: a tool such as Sideloadly on the PC or the Mac signs `BHRAM-unsigned.ipa` with the owner's own Apple ID over the cable. The owner types that password himself. It lasts seven days, then it has to be signed again; remove nothing before, or the wallet on the phone is gone. NFC and App Attest do not work this way: the app then registers the phone without chip evidence, with smaller notes.
- With the paid programme (99 US dollars a year): everything works, also TestFlight. This needs the team number and a signing key as secrets of the repository; that step is not in the workflow yet.

## iPhone on the owner's own Mac
Needs the full Xcode, not only its command line tools: ML-DSA in the Secure Enclave needs Xcode 26, which asks for macOS 15.6 or newer, and about 40 GB of free space. A MacBook Pro of 2017 is not on Apple's list for macOS 15, so expect trouble; GitHub is the safe way.
1. Xcode from the App Store; open it once. `sudo xcode-select -s /Applications/Xcode.app`
2. Rust from rustup.rs, Homebrew from brew.sh, then `brew install xcodegen`.
3. `cd apps/phone/ios && ./make.sh` for the simulator. For the own iPhone with a free Apple ID: `BHRAM_APPLE_TEAM=<team> BHRAM_NO_ENTITLEMENTS=1 ./make.sh`.
4. `open BHRAM.xcodeproj`, choose the iPhone, press Run. On the phone allow it under Settings, General, VPN and Device Management.

## Android on a computer of one's own
JDK 17, Android SDK 36, the NDK (`ANDROID_NDK_HOME`), Rust, Python 3.
1. `apps/phone/core/check.sh` builds and tests the core and writes the Kotlin files.
2. `cd apps/phone/android && ./build-core.sh && ./gradlew :app:assembleDebug`

## Before a release
Once there is an official network: its genesis hash and at least one node go into `network.json`. While the hash is empty, the app asks for an invitation at its first start, as the desktop does.
