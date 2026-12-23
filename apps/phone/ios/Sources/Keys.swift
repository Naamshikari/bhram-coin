import CryptoKit
import DeviceCheck
import Foundation
import LocalAuthentication
import Security

/// An error whose text is meant for the person.
struct Told: Error { let text: String; init(_ t: String) { text = t } }

private let lost = "This phone no longer has the key to the wallet's file. That happens when its passcode is removed. Restore the wallet with your 24 words."

/// The wallet's records on this phone. Each is encrypted with a file key; the
/// file key is locked by a key inside the Secure Enclave, which opens it only
/// after Face ID, Touch ID or the phone's passcode. The code inside the wallet
/// file is a second, separate lock.
///
/// The present wallet lies in the folder `now`. Others of this phone lie beside
/// it, each in one folder, so that they change places in one step. All share the
/// file key.
final class Vault: DeviceStore, Shelf, @unchecked Sendable {
    private let dir: URL
    private var now: URL { dir.appendingPathComponent("now", isDirectory: true) }
    /// The chip has destroyed the key to every file here, for good.
    private var keyGone = false
    private var labelled: String?
    private static let aside = "aside-"
    private let tag: Data
    private let gate = NSLock()
    private var fileKey: SymmetricKey?

    init(name: String = "bhram") {
        dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent(name, isDirectory: true)
        tag = Data("org.bhram.\(name).file".utf8)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        // In no backup and on no other phone.
        var d = dir; var v = URLResourceValues(); v.isExcludedFromBackup = true
        try? d.setResourceValues(v)
    }
    var hasWallet: Bool { FileManager.default.fileExists(atPath: file(.wallet).path) }

    // ---- wallets of this phone that are not in use ----
    struct Other: Identifiable { let id: String, address: String, atMs: UInt64 }
    func others() -> [Other] {
        let all = (try? FileManager.default.contentsOfDirectory(atPath: dir.path)) ?? []
        return all.filter { $0.hasPrefix(Vault.aside) && FileManager.default.fileExists(atPath: dir.appendingPathComponent($0).appendingPathComponent("wallet").path) }
            .map { Other(id: $0, address: (try? String(contentsOf: dir.appendingPathComponent($0).appendingPathComponent("address"), encoding: .utf8)) ?? "", atMs: UInt64($0.dropFirst(Vault.aside.count)) ?? 0) }
            .sorted { $0.atMs > $1.atMs }
    }
    /// Of the present wallet, once it was open.
    var address: String? { try? String(contentsOf: now.appendingPathComponent("address"), encoding: .utf8) }
    /// Public, and readable here, so that a person finds the right one.
    func label(_ address: String) {
        gate.lock(); defer { gate.unlock() }
        if labelled != address, (try? write(Data(address.utf8), now.appendingPathComponent("address"))) != nil { labelled = address }
    }
    func setAside() throws -> String? { gate.lock(); defer { gate.unlock() }; return try putAway() }
    func bringBack(_ name: String) throws {
        gate.lock(); defer { gate.unlock() }
        // Without a wallet in it this is what a failed attempt left.
        if try putAway() == nil { try? FileManager.default.removeItem(at: now) }
        try move(dir.appendingPathComponent(name), now)
    }
    private func putAway() throws -> String? {
        guard hasWallet else { return nil }
        let to = Vault.aside + String(nowMs()); try move(now, dir.appendingPathComponent(to)); return to
    }
    private func move(_ from: URL, _ to: URL) throws { labelled = nil; do { try FileManager.default.moveItem(at: from, to: to) } catch { throw Told("The wallet could not be moved on this phone.") } }
    static var phoneIsLocked: Bool { LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: nil) }

    /// Opens the file key; asks the owner. Call away from the main thread.
    func open() throws { gate.lock(); defer { gate.unlock() }; try unlock() }
    /// Before a wallet is made or brought back. If the chip has destroyed the
    /// key, nobody can read the old files: they go out of the way.
    func openFresh() throws {
        gate.lock(); defer { gate.unlock() }
        do { return try unlock() } catch { if !keyGone { throw error } }
        let lost = dir.appendingPathComponent("lost-" + String(nowMs()), isDirectory: true)
        try? FileManager.default.createDirectory(at: lost, withIntermediateDirectories: true)
        for f in (try? FileManager.default.contentsOfDirectory(atPath: dir.path)) ?? [] where f == "key" || f == "now" || f.hasPrefix(Vault.aside) { try move(dir.appendingPathComponent(f), lost.appendingPathComponent(f)) }
        keyGone = false
        try unlock()
    }
    private func unlock() throws {
        if fileKey != nil { return }
        let at = dir.appendingPathComponent("key")
        guard let sealed = try? Data(contentsOf: at) else {
            if hasWallet || !others().isEmpty { throw Told("The key to this wallet's file is missing on this phone. Restore the wallet with your 24 words.") }
            return try make(at)
        }
        let key: SecKey = try find()
        var e: Unmanaged<CFError>?
        guard let plain = SecKeyCreateDecryptedData(key, .eciesEncryptionCofactorVariableIVX963SHA256AESGCM, sealed as CFData, &e) as Data? else {
            let code = (e?.takeRetainedValue()).map { CFErrorGetCode($0) } ?? 0
            throw Told(code == LAError.userCancel.rawValue || code == Int(errSecUserCanceled) ? "Not opened." : lost)
        }
        fileKey = SymmetricKey(data: plain)
    }
    func close() { gate.lock(); fileKey = nil; gate.unlock() }

    private func make(_ at: URL) throws {
        SecItemDelete([kSecClass: kSecClassKey, kSecAttrApplicationTag: tag] as CFDictionary)
        let owned = Vault.phoneIsLocked
        var e: Unmanaged<CFError>?
        // Without a passcode on the phone the chip cannot ask for the owner.
        guard let access = SecAccessControlCreateWithFlags(nil, owned ? kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly : kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            owned ? [.privateKeyUsage, .userPresence] : [.privateKeyUsage], &e) else { throw Told("This phone cannot keep a key.") }
        var private_: [CFString: Any] = [kSecAttrIsPermanent: true, kSecAttrApplicationTag: tag]
        var about: [CFString: Any] = [kSecAttrKeyType: kSecAttrKeyTypeECSECPrimeRandom, kSecAttrKeySizeInBits: 256]
        if SecureEnclave.isAvailable { about[kSecAttrTokenID] = kSecAttrTokenIDSecureEnclave; private_[kSecAttrAccessControl] = access }
        else { private_[kSecAttrAccessible] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly } // a simulator without an enclave
        about[kSecPrivateKeyAttrs] = private_
        guard let key = SecKeyCreateRandomKey(about as CFDictionary, &e), let open = SecKeyCopyPublicKey(key) else { throw Told("This phone's security chip did not make a key.") }
        let fresh = SymmetricKey(size: .bits256)
        let bytes = fresh.withUnsafeBytes { Data($0) }
        guard let sealed = SecKeyCreateEncryptedData(open, .eciesEncryptionCofactorVariableIVX963SHA256AESGCM, bytes as CFData, &e) as Data? else { throw Told("This phone's security chip did not answer.") }
        do { try write(sealed, at) } catch { throw Told("The key could not be saved.") }
        fileKey = fresh
    }
    private func find() throws -> SecKey {
        let c = LAContext(); c.localizedReason = "Open your wallet"
        var r: CFTypeRef?
        let s = SecItemCopyMatching([kSecClass: kSecClassKey, kSecAttrApplicationTag: tag, kSecReturnRef: true, kSecUseAuthenticationContext: c] as CFDictionary, &r)
        if s == errSecItemNotFound { keyGone = true }
        guard s == errSecSuccess, let r else { throw Told(s == errSecUserCanceled ? "Not opened." : lost) }
        return r as! SecKey
    }

    // ---- DeviceStore, called from the wallet's queue ----
    private func file(_ s: StoreSlot) -> URL { now.appendingPathComponent(name(s)) }
    private func name(_ s: StoreSlot) -> String { switch s { case .wallet: return "wallet"; case .guard: return "guard"; case .phone: return "phone"; case .island: return "island"; case .keeper: return "keeper" } }
    private func write(_ d: Data, _ at: URL) throws { try FileManager.default.createDirectory(at: at.deletingLastPathComponent(), withIntermediateDirectories: true); try d.write(to: at, options: [.atomic, .completeFileProtection]) }
    private func key() throws -> SymmetricKey { guard let k = fileKey else { throw DeviceError.Failed(reason: "the wallet's file is closed") }; return k }

    private func read(_ slot: StoreSlot) throws -> Data? {
        let k = try key(), at = file(slot)
        guard FileManager.default.fileExists(atPath: at.path) else { return nil }
        do { return try AES.GCM.open(AES.GCM.SealedBox(combined: Data(contentsOf: at)), using: k, authenticating: Data(name(slot).utf8)) }
        catch is CryptoKitError { throw DeviceError.Failed(reason: "a file of the wallet is damaged") }
        catch { throw DeviceError.Failed(reason: error.localizedDescription) }
    }
    func load(slot: StoreSlot) throws -> Data? { gate.lock(); defer { gate.unlock() }; return try read(slot) }
    func swap(slot: StoreSlot, expect: StoreExpect, new: Data) throws -> Bool {
        gate.lock(); defer { gate.unlock() }
        let old = try read(slot)
        switch expect {
        case .anything: break
        case .nothing: if old != nil { return false }
        case .digest(let want): guard let old, sha3256(bytes: old) == want else { return false }
        }
        do { try write(AES.GCM.seal(new, using: key(), authenticating: Data(name(slot).utf8)).combined!, file(slot)) }
        catch let e as DeviceError { throw e } catch { throw DeviceError.Failed(reason: error.localizedDescription) }
        return true
    }
}

/// A key made in the Secure Enclave and unable to leave it. It signs
/// hand-overs of offline cash, each time after the owner agreed. From iOS 26
/// it is ML-DSA-65, built to withstand quantum computers; before, P-256.
final class ChipKey: SecurityChip, @unchecked Sendable {
    private let old: SecureEnclave.P256.Signing.PrivateKey?
    private let new: Any?
    /// What the enclave gives out: the key locked by itself, useless elsewhere.
    /// It lies with the wallet that uses it.
    private static let file = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("bhram/now/chip")

    private init(old: SecureEnclave.P256.Signing.PrivateKey?, new: Any?) { self.old = old; self.new = new }

    static func existing() -> ChipKey? {
        guard let b = try? Data(contentsOf: file), let kind = b.first else { return nil }
        let d = b.dropFirst()
        if kind == 2 { if #available(iOS 26, *), let k = try? SecureEnclave.MLDSA65.PrivateKey(dataRepresentation: Data(d)) { return ChipKey(old: nil, new: k) }; return nil }
        return (try? SecureEnclave.P256.Signing.PrivateKey(dataRepresentation: Data(d))).map { ChipKey(old: $0, new: nil) }
    }
    func sign(message: Data) throws -> Data {
        do {
            if #available(iOS 26, *), let k = new as? SecureEnclave.MLDSA65.PrivateKey { return try k.signature(for: message) }
            if let k = old { return try k.signature(for: message).derRepresentation }
        } catch { throw DeviceError.Failed(reason: "the security chip did not sign") }
        throw DeviceError.Failed(reason: "no chip key")
    }

    /// A new key and Apple's word that this app on a real iPhone made it, for
    /// `challenge`. Call away from the main thread.
    static func make(challenge: Data) throws -> (ChipKey, Data) {
        let service = DCAppAttestService.shared
        guard SecureEnclave.isAvailable, service.isSupported else { throw Told("This phone cannot prove its chip.") }
        var e: Unmanaged<CFError>?
        guard let access = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, [.privateKeyUsage, .userPresence], &e) else { throw Told("This phone cannot keep a key.") }
        let made: ChipKey, open: Data, keep: Data
        if #available(iOS 26, *) {
            let k = try SecureEnclave.MLDSA65.PrivateKey(accessControl: access)
            (made, open, keep) = (ChipKey(old: nil, new: k), k.publicKey.rawRepresentation, Data([2]) + k.dataRepresentation)
        } else {
            let k = try SecureEnclave.P256.Signing.PrivateKey(accessControl: access)
            (made, open, keep) = (ChipKey(old: k, new: nil), k.publicKey.x963Representation, Data([1]) + k.dataRepresentation)
        }
        let about = try appleClientData(challenge: challenge, enclaveKey: open)
        let id = try wait { service.generateKey(completionHandler: $0) }
        let word = try wait { service.attestKey(id, clientDataHash: about, completionHandler: $0) }
        try keep.write(to: file, options: [.atomic, .completeFileProtection])
        return (made, try appleEvidence(attestation: word, enclaveKey: open))
    }
    private static func wait<T>(_ start: (@escaping (T?, Error?) -> Void) -> Void) throws -> T {
        let done = DispatchSemaphore(value: 0); var got: T?; var bad: Error?
        start { got = $0; bad = $1; done.signal() }
        done.wait()
        guard let got else { throw bad ?? Told("Apple did not answer.") }
        return got
    }
}
