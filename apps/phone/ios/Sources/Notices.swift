import BackgroundTasks
import Foundation
import UserNotifications

final class Dates: DateWriter, @unchecked Sendable { func date(ms: UInt64) -> String { BHRAM.date(ms) } }

/// Notices while the app is closed, without anybody's push server.
///
/// - iOS wakes the app now and then to ask the person's own node, for payments,
///   a takeover and coins leaving a vault. iOS alone decides when: often a few
///   times a day, not at all if the app is rarely opened, if background
///   refresh is off, or after the app was swiped away.
/// - Dates that are known already, such as the last moment to settle offline
///   cash, are handed to iOS and shown on time in any case.
///
/// What is read then holds the address and no key.
final class Notices: @unchecked Sendable {
    static let task = "org.bhram.app.look"
    private let store = UserDefaults.standard
    private let list: URL
    private let center = UNUserNotificationCenter.current()
    init() {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("bhram", isDirectory: true)
        list = dir.appendingPathComponent("watch")
    }
    var on: Bool { store.bool(forKey: "notices") }
    private var direct: Bool { store.string(forKey: "onion") == nil }

    /// Once, before the app has finished starting.
    func register() { BGTaskScheduler.shared.register(forTaskWithIdentifier: Self.task, using: .global()) { [self] t in plan(); let w = DispatchWorkItem { self.look(); t.setTaskCompleted(success: true) }; t.expirationHandler = { t.setTaskCompleted(success: false) }; DispatchQueue.global().async(execute: w) } }
    /// Through Tor there is no look from the background: connecting takes
    /// longer than iOS gives, and the open way must not be used.
    func plan() {
        BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: Self.task)
        guard on, direct else { return }
        let r = BGAppRefreshTaskRequest(identifier: Self.task); r.earliestBeginDate = Date(timeIntervalSinceNow: 1800)
        try? BGTaskScheduler.shared.submit(r)
    }
    func turn(_ want: Bool, _ done: @escaping (Bool) -> Void) {
        guard want else { store.set(false, forKey: "notices"); try? FileManager.default.removeItem(at: list); center.removeAllPendingNotificationRequests(); plan(); return done(false) }
        center.requestAuthorization(options: [.alert, .sound]) { yes, _ in DispatchQueue.main.async { self.store.set(yes, forKey: "notices"); self.plan(); done(yes) } }
    }
    /// After every look of the open wallet, on its queue.
    func keep(_ w: PhoneWallet) {
        guard on else { return }
        if let l = try? w.watchList() { write(l) }
        guard let all = try? w.reminders(nowMs: nowMs(), dates: Dates()) else { return }
        center.getPendingNotificationRequests { [center] old in
            let ids = Set(all.map(\.notice.id)), have = Set(old.map(\.identifier))
            center.removePendingNotificationRequests(withIdentifiers: have.filter { $0.hasPrefix("due-") && !ids.contains($0) })
            // The first date that was set stays.
            for r in all where !have.contains(r.notice.id) {
                let wait = (Double(r.atMs) - Double(nowMs())) / 1000; if wait > 1 { center.add(Self.note(r.notice, UNTimeIntervalNotificationTrigger(timeInterval: wait, repeats: false))) }
            }
        }
    }
    private static func note(_ n: PhoneNotice, _ at: UNNotificationTrigger?) -> UNNotificationRequest {
        let c = UNMutableNotificationContent(); c.title = n.title; c.body = n.text; c.sound = .default
        return UNNotificationRequest(identifier: n.id, content: c, trigger: at)
    }
    // Readable while the phone is locked, unlike the wallet; in no backup,
    // because its folder is in none.
    private func write(_ t: String) { try? Data(t.utf8).write(to: list, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication]) }
    private func look() {
        guard on, direct, let l = try? String(contentsOf: list, encoding: .utf8) else { return }
        let n = HttpNode(); n.address = store.string(forKey: "node") ?? Network.own.nodes.first
        guard n.address != nil, let r = try? watchLook(node: n, genesis: Network.own.genesis, list: l, dates: Dates()) else { return }
        for x in r.notices { center.add(Self.note(x, nil)) }
        write(r.list)
    }
}
